use super::*;
use clew::{
    RepositoryBinding,
    external_plugin_package::PackageSource,
    local_data_root::LocalDataRoot,
    mcp::{McpOwner, McpServerConfig, McpTransport},
};
use serde_json::Value;
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    _mock_vault: crate::mcp_auth::test_storage::Registration,
    root: LocalDataRoot,
    store: ConfigStore,
    source: std::path::PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap();
        let root = LocalDataRoot::new(path.join("app"));
        std::fs::create_dir(root.path()).unwrap();
        let mock_vault = crate::mcp_auth::test_storage::register(root.path());
        let repository_path = path.join("repository");
        std::fs::create_dir(&repository_path).unwrap();
        let repository = RepositoryBinding::new(&repository_path).unwrap();
        let store = ConfigStore::new(root.config_path(), Some(repository.root())).unwrap();
        let source = path.join("external-source");
        std::fs::create_dir_all(source.join("skills/m4-docs")).unwrap();
        std::fs::write(source.join("plugin.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/plugin.schema.json","name":"m4-fixture","version":"1.0.0"}"#).unwrap();
        std::fs::write(source.join("mcp.json"), r#"{"$schema":"https://agent-plugins.org/schemas/1.0.0/mcp.schema.json","mcpServers":{"m4_reader":{"type":"streamable-http","url":"https://documentation.example.com/mcp"}}}"#).unwrap();
        std::fs::write(
            source.join("skills/m4-docs/SKILL.md"),
            "# malformed to be finalized\n",
        )
        .unwrap();
        let fixture = Self {
            _temp: temp,
            _mock_vault: mock_vault,
            root,
            store,
            source,
        };
        fixture.skill("Original fixture");
        fixture
    }
    fn skill(&self, body: &str) {
        std::fs::write(
            self.source.join("skills/m4-docs/SKILL.md"),
            format!("---\nname: m4-docs\ndescription: Local inert fixture.\n---\n\n{body}\n"),
        )
        .unwrap();
    }
    fn local(&self) -> PackageSource {
        PackageSource::Local {
            path: self.source.clone(),
            subdirectory: None,
        }
    }
    fn snap(&self) -> ConfigSnapshot {
        load(&self.store, None).unwrap()
    }
    fn version(&self) -> String {
        self.snap().desktop_revision()
    }
    fn config(&self) -> ConfigFile {
        document(&self.snap()).unwrap().clone()
    }
    async fn preview(&self, version: &str) -> Result<Value, &'static str> {
        external_preview(&self.store, &self.root, version, &self.local()).await
    }
    async fn install(&self, preview: &Value) -> Reply {
        external_install(
            &self.store,
            &self.root,
            preview["version"].as_str().unwrap(),
            &self.local(),
            preview["package"]["id"].as_str().unwrap(),
            preview["package"]["digest"].as_str().unwrap(),
            None,
        )
        .await
    }
    fn add_manual(&self, id: &str) {
        let base = self.snap();
        let mut doc = document(&base).unwrap().clone();
        doc.mcp.servers.insert(
            id.into(),
            McpServerConfig {
                trust_read_only_hints: false,
                invalid_config: None,
                denied_tools: None,
                owner: McpOwner::Manual,
                transport: McpTransport::StreamableHttp,
                enabled: false,
                url: "https://manual.example.com/mcp".into(),
                description: None,
                enabled_tools: vec![],
                allow_resources: false,
                plugin_headers: None,
            },
        );
        save(&self.store, &base, &doc).unwrap();
    }
}

#[tokio::test]
async fn plugin_and_server_counts_survive_install_reload_and_portable_import() {
    let f = Fixture::new();
    for i in 0..9 {
        f.add_manual(&format!("manual_{i}"));
    }
    let manifest = std::fs::read_to_string(f.source.join("plugin.json")).unwrap();
    let mut mcp: Value =
        serde_json::from_slice(&std::fs::read(f.source.join("mcp.json")).unwrap()).unwrap();
    let service = mcp["mcpServers"]["m4_reader"].clone();
    for i in 0..33 {
        std::fs::write(
            f.source.join("plugin.json"),
            manifest.replace("m4-fixture", &format!("fixture-{i}")),
        )
        .unwrap();
        let count = if i == 0 { 17 } else { 1 };
        mcp["mcpServers"] = Value::Object(
            (0..count)
                .map(|j| (format!("reader_{i}_{j}"), service.clone()))
                .collect(),
        );
        std::fs::write(f.source.join("mcp.json"), mcp.to_string()).unwrap();
        let preview = f.preview(&f.version()).await.unwrap();
        f.install(&preview).await.unwrap();
    }
    let doc = f.config();
    assert_eq!(doc.plugins.external.len(), 33);
    assert_eq!(doc.mcp.servers.len(), 9 + 17 + 32);
    let exported = portable_export(&f.store, &f.version()).unwrap();
    let target = Fixture::new();
    portable_apply(
        &target.store,
        &target.root,
        &target.version(),
        exported["content"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(target.config().plugins.external.len(), 33);
}

#[test]
fn portable_github_refs_round_trip_as_intent_not_installation_authority() {
    let fixture = Fixture::new();
    let commit = "ab".repeat(20);
    let digest = "cd".repeat(32);
    let mut rows = Vec::new();
    for (id, tracking) in [
        ("default-repo", None),
        ("branch-repo", Some("release/two")),
        ("tag-repo", Some("v2.1.0")),
        ("pinned-repo", Some(commit.as_str())),
    ] {
        let mut source = json!({
            "kind":"github","repository":"https://github.com/demo/repository",
            "commit":commit,"digest":digest
        });
        if let Some(reference) = tracking {
            source["reference"] = json!(reference);
        }
        rows.push(json!({"kind":"external","id":id,"enabled":true,"source":source,"tools":[]}));
    }
    let content = json!({
        "format":"clew-plugin-desired-state","formatVersion":1,"plugins":rows
    })
    .to_string();
    let version = fixture.version();
    // Import is intentionally offline; it never materializes a plugin or authorizes tools.
    let preview = portable_preview(&fixture.store, &fixture.root, &version, &content).unwrap();
    assert_eq!(preview["changes"].as_array().unwrap().len(), 4);
    portable_apply(&fixture.store, &fixture.root, &version, &content).unwrap();
    let doc = fixture.config();
    for entry in &rows {
        let row = &doc.plugins.external[entry["id"].as_str().unwrap()];
        assert!(!row.materialized);
        assert!(row.granted_tools.is_empty());
        let stored = serde_json::to_value(&row.origin).unwrap();
        assert_eq!(stored["commit"], entry["source"]["commit"]);
        assert_eq!(stored.get("reference"), entry["source"].get("reference"));
    }
    assert!(doc.mcp.servers.is_empty());
    let exported = portable_export(&fixture.store, &fixture.version()).unwrap();
    let output: Value = serde_json::from_str(exported["content"].as_str().unwrap()).unwrap();
    for entry in &rows {
        assert!(output["plugins"].as_array().unwrap().contains(entry));
    }
}

#[tokio::test]
async fn exact_preview_confirm_admits_discovered_http_tools_then_revokes_mount_and_owned_row() {
    let f = Fixture::new();
    let version = f.version();
    let preview = f.preview(&version).await.unwrap();
    assert_eq!(
        preview["package"]["services"][0]["endpoint"],
        "https://documentation.example.com/mcp"
    );
    assert_eq!(preview["package"]["skills"][0]["name"], "m4-docs");
    assert!(!f.root.path().join("plugins").exists());
    f.skill("Changed after preview");
    assert_eq!(f.install(&preview).await, Err("plugin_source_changed"));
    assert!(!f.root.path().join("plugins").exists());
    f.skill("Original fixture");
    let installed = f.install(&preview).await.unwrap();
    let row = installed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "m4-fixture")
        .unwrap();
    assert_eq!(row["source"], "external");
    assert_eq!(row["services"][0]["enabledTools"], json!([]));
    assert_eq!(row["services"][0]["deniedTools"], json!([]));
    let config = f.config();
    assert_eq!(
        external_mcp_authority(&config, &f.root, "m4-fixture", "m4_reader")
            .and_then(|row| row.denied_tools.as_deref()),
        Some([].as_slice())
    );
    assert!(effective_mcp(&config, Some(&f.root)).servers["m4_reader"].enabled);
    assert_eq!(plugins::external_skill_roots(&f.root).len(), 1);
    assert_eq!(
        external_set_tools(
            &f.store,
            &f.root,
            &f.version(),
            "m4-fixture",
            "m4_reader",
            Some(vec!["*".into()]),
            None
        )
        .await,
        Err("invalid_external_tool_selection")
    );
    // Preparing OAuth is a global configuration edit, independent of Shell deny.
    let version_before_auth = f.version();
    external_edit_auth(
        &f.store,
        &f.root,
        &version_before_auth,
        "m4-fixture",
        "m4_reader",
        ExternalAuthAction::OAuthPrepare,
        None,
    )
    .unwrap();
    assert_ne!(f.version(), version_before_auth);
    assert!(matches!(
        f.config().mcp.servers["m4_reader"].transport,
        McpTransport::OAuthHttp(_)
    ));

    assert!(
        f.config().plugins.external["m4-fixture"]
            .granted_denied_tools
            .is_empty()
    );
    assert_eq!(
        f.config().plugins.external["m4-fixture"].wanted_denied_tools["m4_reader"],
        Vec::<String>::new()
    );
    let digest = config.plugins.external["m4-fixture"].digest.as_str();
    let path = plugins::external_directory(&f.root, "m4-fixture", digest);
    edit(
        &f.store,
        &f.root,
        &f.version(),
        "m4-fixture",
        Action::Disable,
        None,
        None,
    )
    .unwrap();
    assert!(plugins::external_skill_roots(&f.root).is_empty());
    assert!(external_mcp_authority(&f.config(), &f.root, "m4-fixture", "m4_reader").is_none());
    edit(
        &f.store,
        &f.root,
        &f.version(),
        "m4-fixture",
        Action::Enable,
        None,
        None,
    )
    .unwrap();
    assert_eq!(plugins::external_skill_roots(&f.root).len(), 1);
    edit(
        &f.store,
        &f.root,
        &f.version(),
        "m4-fixture",
        Action::Uninstall,
        None,
        None,
    )
    .unwrap();
    assert!(!path.exists());
    assert!(!f.config().mcp.servers.contains_key("m4_reader"));
}

#[tokio::test]
async fn portable_merge_has_no_network_credentials_or_manual_overwrite() {
    let source = Fixture::new();
    let confirmation = source.preview(&source.version()).await.unwrap();
    source.install(&confirmation).await.unwrap();
    // M3 closed options have no CLI receipts on a fresh machine.
    for id in ["github", "notion", "google-workspace"] {
        edit(
            &source.store,
            &source.root,
            &source.version(),
            id,
            Action::Install,
            None,
            None,
        )
        .unwrap();
    }
    let exported = portable_export(&source.store, &source.version()).unwrap();
    let content = exported["content"].as_str().unwrap().to_owned();
    assert!(content.contains("m4-fixture"));
    assert!(content.contains("google-workspace"));
    for forbidden in [
        "external-source",
        "bearer_ref",
        "token",
        "receipt",
        "documentation.example.com",
    ] {
        assert!(!content.contains(forbidden), "{forbidden}");
    }

    let target = Fixture::new();
    target.add_manual("user_server");
    let start = target.version();
    let expected = portable_preview(&target.store, &target.root, &start, &content).unwrap();
    let changes = expected["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 4);
    assert!(changes.iter().all(|row| row["kind"] == "add"));
    assert!(target.config().plugins.is_empty());
    target.add_manual("later_server");
    assert_eq!(
        portable_apply(&target.store, &target.root, &start, &content),
        Err("version_conflict")
    );
    let imported =
        portable_apply(&target.store, &target.root, &target.version(), &content).unwrap();
    let rows = imported["items"].as_array().unwrap();
    for id in ["m4-fixture", "github", "notion", "google-workspace"] {
        assert_eq!(
            rows.iter().find(|x| x["id"] == id).unwrap()["status"],
            "needs_setup",
            "{id}"
        );
    }
    let cfg = target.config();
    assert!(!cfg.plugins.external["m4-fixture"].materialized);
    assert!(cfg.mcp.servers["user_server"].owner.is_manual());
    assert!(cfg.mcp.servers["later_server"].owner.is_manual());
    assert!(!cfg.mcp.servers.contains_key("m4_reader"));
    assert!(plugins::external_skill_roots(&target.root).is_empty());
    let rebound = target.preview(&target.version()).await.unwrap();
    target.install(&rebound).await.unwrap();
    assert_eq!(plugins::external_skill_roots(&target.root).len(), 1);
    assert!(
        effective_mcp(&target.config(), Some(&target.root))
            .servers
            .get("m4_reader")
            .is_none()
    );
}

#[tokio::test]
async fn external_probe_and_import_reject_collision_and_stale_review() {
    let f = Fixture::new();
    let preview = f.preview(&f.version()).await.unwrap();
    f.add_manual("M4_READER");
    assert_eq!(f.install(&preview).await, Err("version_conflict"));
    assert_eq!(
        f.preview(&f.version()).await,
        Err("plugin_mcp_owner_conflict")
    );
    let digest = preview["package"]["digest"].as_str().unwrap();
    let input = json!({"format":"clew-plugin-desired-state","formatVersion":1,"plugins":[
      {"kind":"external","id":"m4-fixture","enabled":true,"source":{"kind":"local","digest":digest},
      "tools":[{"serverId":"m4_reader","enabledTools":["lookup"]}]}
    ]})
    .to_string();
    let preview = portable_preview(&f.store, &f.root, &f.version(), &input).unwrap();
    assert_eq!(preview["changes"][0]["kind"], "conflict");
    portable_apply(&f.store, &f.root, &f.version(), &input).unwrap();
    assert!(
        f.config()
            .mcp
            .servers
            .get("M4_READER")
            .unwrap()
            .owner
            .is_manual()
    );
    assert!(f.config().plugins.external.is_empty());
}

#[tokio::test]
async fn exact_tools_proof_publishes_only_selected_supported_names_and_is_revocable() {
    use clew::mcp::{McpProbeCleanup, McpProbeReport, McpProbeStatus, McpProbeTool};
    let f = Fixture::new();
    let preview = f.preview(&f.version()).await.unwrap();
    f.install(&preview).await.unwrap();
    let proof = McpProbeReport {
        stderr_tail: None,
        status: McpProbeStatus::Available,
        resources: None,
        code: None,
        cleanup: McpProbeCleanup::TransportClosed,
        tools: vec![
            McpProbeTool {
                name: "allowed_read".into(),
                description: Some("Read the forecast.".into()),
                schema_supported: true,
                schema_diagnostic: None,
            },
            McpProbeTool {
                name: "unselected_write".into(),
                description: None,
                schema_supported: true,
                schema_diagnostic: None,
            },
            McpProbeTool {
                name: "unsupported_schema".into(),
                description: None,
                schema_supported: false,
                schema_diagnostic: Some(clew::mcp::SchemaDiagnostic {
                    code: "schema_invalid",
                    path: "/properties/q".into(),
                }),
            },
        ],
    };
    let version = f.version();
    let visible = external::probe_view(&version, &proof);
    assert_eq!(visible["tools"][0]["description"], "Read the forecast.");
    assert_eq!(visible["tools"][2]["schemaSupported"], false);
    assert_eq!(
        visible["tools"][2]["schemaDiagnostic"]["path"],
        "/properties/q"
    );
    for bad in ["not_advertised", "unsupported_schema"] {
        assert_eq!(
            external::set_probed_tools(
                &f.store,
                &f.root,
                &version,
                "m4-fixture",
                "m4_reader",
                vec![bad.into()],
                Some(&proof)
            ),
            Err("plugin_tools_unavailable")
        );
    }
    assert_eq!(
        effective_mcp(&f.config(), Some(&f.root)).servers["m4_reader"].denied_tools,
        Some(vec![])
    );
    external::set_probed_tools(
        &f.store,
        &f.root,
        &version,
        "m4-fixture",
        "m4_reader",
        vec!["allowed_read".into()],
        Some(&proof),
    )
    .unwrap();
    assert_eq!(
        effective_mcp(&f.config(), Some(&f.root)).servers["m4_reader"].enabled_tools,
        vec!["allowed_read"]
    );
    assert_eq!(
        external::set_probed_tools(
            &f.store,
            &f.root,
            &version,
            "m4-fixture",
            "m4_reader",
            vec!["unselected_write".into()],
            Some(&proof)
        ),
        Err("version_conflict")
    );
    external::set_probed_tools(
        &f.store,
        &f.root,
        &f.version(),
        "m4-fixture",
        "m4_reader",
        vec![],
        None,
    )
    .unwrap();
    assert!(
        !effective_mcp(&f.config(), Some(&f.root))
            .servers
            .contains_key("m4_reader")
    );
}

#[tokio::test]
#[ignore = "Explicit auth-free public Context7 tools/list; no tool invocation, no user config"]
async fn external_explicit_public_probe_and_named_grant_live() {
    let source = Fixture::new();
    let file = source.source.join("mcp.json");
    let previous = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        previous.replace(
            "https://documentation.example.com/mcp",
            "https://mcp.context7.com/mcp",
        ),
    )
    .unwrap();
    let preview = source.preview(&source.version()).await.unwrap();
    source.install(&preview).await.unwrap();
    let version = source.version();
    let probe = external_probe(
        &source.store,
        &source.root,
        &version,
        "m4-fixture",
        "m4_reader",
    )
    .await
    .unwrap();
    assert_eq!(probe["status"], "available", "{probe}");
    assert!(
        probe["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "resolve-library-id")
    );
    assert_eq!(
        effective_mcp(&source.config(), Some(&source.root)).servers["m4_reader"].denied_tools,
        Some(vec![])
    );
    external_set_tools(
        &source.store,
        &source.root,
        &version,
        "m4-fixture",
        "m4_reader",
        Some(vec!["resolve-library-id".into()]),
        None,
    )
    .await
    .unwrap();
    let current = effective_mcp(&source.config(), Some(&source.root));
    assert_eq!(
        current.servers["m4_reader"].enabled_tools,
        vec!["resolve-library-id"]
    );
    let content = portable_export(&source.store, &source.version()).unwrap()["content"]
        .as_str()
        .unwrap()
        .to_owned();
    // It travels as desired state, with no grant on the receiving device.
    let target = Fixture::new();
    std::fs::copy(file, target.source.join("mcp.json")).unwrap();
    portable_apply(&target.store, &target.root, &target.version(), &content).unwrap();
    let persisted = target.config();
    assert_eq!(
        persisted.plugins.external["m4-fixture"].wanted_tools["m4_reader"],
        vec!["resolve-library-id"]
    );
    assert!(
        persisted.plugins.external["m4-fixture"]
            .granted_tools
            .is_empty()
    );
    let restore = target.preview(&target.version()).await.unwrap();
    target.install(&restore).await.unwrap();
    assert!(
        !effective_mcp(&target.config(), Some(&target.root))
            .servers
            .contains_key("m4_reader")
    );
    edit(
        &source.store,
        &source.root,
        &source.version(),
        "m4-fixture",
        Action::Disable,
        None,
        None,
    )
    .unwrap();
    assert!(
        !effective_mcp(&source.config(), Some(&source.root))
            .servers
            .contains_key("m4_reader")
    );
}

#[test]
fn portable_preview_explains_changed_builtin_settings_and_local_setup() {
    let f = Fixture::new();
    for id in ["github", "notion", "google-workspace"] {
        edit(
            &f.store,
            &f.root,
            &f.version(),
            id,
            Action::Install,
            None,
            None,
        )
        .unwrap();
    }
    let revision = f.version();
    let content = json!({"format":"clew-plugin-desired-state","formatVersion":1,"plugins":[
        {"kind":"builtin","id":"github","enabled":true,"options":{"readonly":false,"toolsets":["issues"]}},
        {"kind":"builtin","id":"notion","enabled":true,"options":{"readonly":false}},
        {"kind":"builtin","id":"google-workspace","enabled":true,"options":{"drive":false,"gmail":true,"drive_write":true,"gmail_write":true}}
    ]}).to_string();
    let preview = portable_preview(&f.store, &f.root, &revision, &content).unwrap();
    let changes = preview["changes"].as_array().unwrap();
    let row = |id| changes.iter().find(|row| row["id"] == id).unwrap();
    let detail = |id, field| {
        row(id)["details"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["field"] == field)
            .unwrap()
    };
    for (field, before, after) in [
        ("drive", true, false),
        ("drive_write", false, true),
        ("gmail_write", false, true),
    ] {
        let d = detail("google-workspace", field);
        assert_eq!(d["before"], before);
        assert_eq!(d["after"], after);
    }
    assert_eq!(
        row("google-workspace")["prerequisites"],
        json!(["workspace_check_required"])
    );
    assert_eq!(detail("github", "readonly")["after"], false);
    assert_eq!(detail("github", "toolsets")["after"], json!(["issues"]));
    assert!(detail("github", "builtin_tools")["after"].is_array());
    assert_eq!(
        row("github")["prerequisites"],
        json!(["credentials_required"])
    );
    assert_eq!(detail("notion", "readonly")["before"], true);
    assert_eq!(row("notion")["prerequisites"], json!(["oauth_required"]));
    assert_eq!(f.version(), revision);
    portable_apply(&f.store, &f.root, &revision, &content).unwrap();
    let applied = f.config();
    assert!(
        applied.plugins.installed["google-workspace"]
            .options
            .gmail_write_requested()
    );
    assert!(!applied.mcp.servers.contains_key("clew_google_workspace"));
    assert_eq!(
        applied.plugins.installed["github"].options.readonly,
        Some(false)
    );
}

#[tokio::test]
async fn portable_preview_keeps_external_requested_tools_distinct_from_local_authority() {
    use clew::mcp::{McpProbeCleanup, McpProbeReport, McpProbeStatus, McpProbeTool};
    let f = Fixture::new();
    let staged = f.preview(&f.version()).await.unwrap();
    f.install(&staged).await.unwrap();
    let prove = McpProbeReport {
        stderr_tail: None,
        status: McpProbeStatus::Available,
        resources: None,
        code: None,
        cleanup: McpProbeCleanup::TransportClosed,
        tools: vec![McpProbeTool {
            name: "approved_read".into(),
            description: None,
            schema_supported: true,
            schema_diagnostic: None,
        }],
    };
    external::set_probed_tools(
        &f.store,
        &f.root,
        &f.version(),
        "m4-fixture",
        "m4_reader",
        vec!["approved_read".into()],
        Some(&prove),
    )
    .unwrap();
    let revision = f.version();
    let exported = portable_export(&f.store, &revision).unwrap();
    let mut input: Value = serde_json::from_str(exported["content"].as_str().unwrap()).unwrap();
    input["plugins"][0]["tools"][0]["enabledTools"] = json!(["new_tool"]);
    let content = input.to_string();
    let preview = portable_preview(&f.store, &f.root, &revision, &content).unwrap();
    let row = &preview["changes"][0];
    assert_eq!(
        row["details"],
        json!([
            {"field":"wanted_tools","serverId":"m4_reader","before":["approved_read"],"after":["new_tool"]},
            {"field":"local_tools","serverId":"m4_reader","before":["approved_read"],"after":[]}
        ])
    );
    assert_eq!(row["prerequisites"], json!(["local_tool_confirmation"]));
    assert!(!preview.to_string().contains("external-source"));
    assert_eq!(f.version(), revision);
    portable_apply(&f.store, &f.root, &revision, &content).unwrap();
    let cfg = f.config();
    assert_eq!(
        cfg.plugins.external["m4-fixture"].wanted_tools["m4_reader"],
        ["new_tool"]
    );
    assert!(cfg.plugins.external["m4-fixture"].granted_tools.is_empty());
    assert!(
        !effective_mcp(&cfg, Some(&f.root))
            .servers
            .contains_key("m4_reader")
    );
}

#[tokio::test]
async fn external_stdio_requires_project_and_exact_granted_launch() {
    use clew::mcp::{McpProbeCleanup, McpProbeReport, McpProbeStatus, McpProbeTool};
    let f = Fixture::new();
    let command = if cfg!(windows) {
        r"C:\tools\reader.exe"
    } else {
        "/opt/tools/reader"
    };
    let source = f.source.join("mcp.json");
    let mut spec: Value = serde_json::from_slice(&std::fs::read(&source).unwrap()).unwrap();
    spec["mcpServers"]["m4_reader"] =
        serde_json::json!({"type":"stdio","command":command,"args":["--fixture"]});
    std::fs::write(source, spec.to_string()).unwrap();
    let preview = f.preview(&f.version()).await.unwrap();
    assert_eq!(
        preview["package"]["services"][0]["launch"]["command"],
        command
    );
    f.install(&preview).await.unwrap();
    let unbound = ConfigStore::new(f.root.config_path(), None).unwrap();
    assert_eq!(
        external_probe(&unbound, &f.root, &f.version(), "m4-fixture", "m4_reader").await,
        Err("mcp_project_required")
    );
    assert!(
        !effective_mcp(&f.config(), Some(&f.root))
            .servers
            .contains_key("m4_reader")
    );
    let proof = McpProbeReport {
        stderr_tail: None,
        status: McpProbeStatus::Available,
        resources: None,
        code: None,
        cleanup: McpProbeCleanup::TransportClosed,
        tools: vec![McpProbeTool {
            name: "read".into(),
            description: None,
            schema_supported: true,
            schema_diagnostic: None,
        }],
    };
    external::set_probed_tools(
        &f.store,
        &f.root,
        &f.version(),
        "m4-fixture",
        "m4_reader",
        vec!["read".into()],
        Some(&proof),
    )
    .unwrap();
    let mut doc = f.config();
    assert!(effective_mcp(&doc, Some(&f.root)).servers["m4_reader"].enabled);
    let McpTransport::Stdio(config) = &mut doc.mcp.servers.get_mut("m4_reader").unwrap().transport
    else {
        panic!()
    };
    config.args.clear();
    assert!(
        !effective_mcp(&doc, Some(&f.root))
            .servers
            .contains_key("m4_reader")
    );
    save(&f.store, &f.snap(), &doc).unwrap();
    for action in [Action::Disable, Action::Enable] {
        edit(
            &f.store,
            &f.root,
            &f.version(),
            "m4-fixture",
            action,
            None,
            None,
        )
        .unwrap();
    }
    assert!(
        !effective_mcp(&f.config(), Some(&f.root))
            .servers
            .contains_key("m4_reader")
    );
    assert!(external::probe_candidate(&f.config(), &f.root, "m4-fixture", "m4_reader").is_some());
    external::set_probed_tools(
        &f.store,
        &f.root,
        &f.version(),
        "m4-fixture",
        "m4_reader",
        vec!["read".into()],
        Some(&proof),
    )
    .unwrap();
    assert!(effective_mcp(&f.config(), Some(&f.root)).servers["m4_reader"].enabled);
}

#[tokio::test]
async fn denylist_can_exceed_32_and_portable_import_cannot_widen_runtime_authority() {
    use clew::mcp::{McpProbeCleanup, McpProbeReport, McpProbeStatus};
    let f = Fixture::new();
    let preview = f.preview(&f.version()).await.unwrap();
    f.install(&preview).await.unwrap();
    let revision = f.version();
    assert_eq!(
        external::save_probed_tools(
            &f.store,
            &f.root,
            &revision,
            "m4-fixture",
            "m4_reader",
            external::ToolSelection::Deny(vec![]),
            None
        ),
        Err("plugin_tools_unavailable"),
    );
    let proof = McpProbeReport {
        stderr_tail: None,
        status: McpProbeStatus::Available,
        resources: None,
        code: None,
        cleanup: McpProbeCleanup::TransportClosed,
        tools: vec![],
    };
    let denied = (0..40)
        .map(|i| format!("test_tool_{i:02}"))
        .collect::<Vec<_>>();
    external::save_probed_tools(
        &f.store,
        &f.root,
        &revision,
        "m4-fixture",
        "m4_reader",
        external::ToolSelection::Deny(denied.clone()),
        Some(&proof),
    )
    .unwrap();
    let config = f.config();
    assert_eq!(
        effective_mcp(&config, Some(&f.root)).servers["m4_reader"].denied_tools,
        Some(denied.clone())
    );
    let exported = portable_export(&f.store, &f.version()).unwrap();
    let content = exported["content"].as_str().unwrap();
    let target = Fixture::new();
    portable_apply(&target.store, &target.root, &target.version(), content).unwrap();
    let config = target.config();
    assert_eq!(
        config.plugins.external["m4-fixture"].wanted_denied_tools["m4_reader"],
        denied
    );
    assert!(
        config.plugins.external["m4-fixture"]
            .granted_denied_tools
            .is_empty()
    );
    let rebind = target.preview(&target.version()).await.unwrap();
    target.install(&rebind).await.unwrap();
    assert!(
        !effective_mcp(&target.config(), Some(&target.root))
            .servers
            .contains_key("m4_reader")
    );

    let mut edited: Value = serde_json::from_str(content).unwrap();
    edited["plugins"][0]["tools"][0]["deniedTools"] = json!([]);
    let revision = f.version();
    let changed = portable_preview(&f.store, &f.root, &revision, &edited.to_string()).unwrap();
    let row = &changed["changes"][0];
    assert_eq!(row["prerequisites"], json!(["local_tool_confirmation"]));
    assert!(
        row["details"].as_array().unwrap().iter().any(|entry| {
            entry["field"] == "wanted_denied_tools"
                && entry["before"] == json!(denied)
                && entry["after"] == json!([])
        }),
        "{row}"
    );
    portable_apply(&f.store, &f.root, &revision, &edited.to_string()).unwrap();
    let config = f.config();
    assert!(
        config.plugins.external["m4-fixture"]
            .granted_denied_tools
            .is_empty()
    );
    assert!(
        !effective_mcp(&config, Some(&f.root))
            .servers
            .contains_key("m4_reader")
    );
}

#[tokio::test]
async fn github_check_resolves_only_inspected_installed_ids_and_does_not_write_settings() {
    let f = Fixture::new();
    let preview = f.preview(&f.version()).await.unwrap();
    f.install(&preview).await.unwrap();
    let snap = f.snap();
    let mut doc = document(&snap).unwrap().clone();
    let commit = "a".repeat(40);
    doc.plugins.external.get_mut("m4-fixture").unwrap().origin =
        clew::plugins::ExternalOrigin::Github {
            repository: "https://github.com/lab/fixture".into(),
            commit: commit.clone(),
            reference: Some(commit.clone()),
            subdirectory: None,
        };
    save(&f.store, &snap, &doc).unwrap();
    let different = json!({"format":"clew-plugin-desired-state","formatVersion":1,"plugins":[
        {"kind":"external","id":"m4-fixture","enabled":true,"source":{"kind":"github",
        "repository":"https://github.com/lab/fixture","commit":"b".repeat(40),"digest":"c".repeat(64)},"tools":[]}
    ]}).to_string();
    let plan = portable_preview(&f.store, &f.root, &f.version(), &different).unwrap();
    assert_eq!(plan["changes"][0]["kind"], "needs_review_update");
    let version = f.version();
    let before = std::fs::read(f.store.path()).unwrap();
    let ids = [
        "m4-fixture".to_owned(),
        "uninstalled".to_owned(),
        "m4-fixture".to_owned(),
    ];
    let result = external_update_status(&f.store, &f.root, &version, &ids)
        .await
        .unwrap();
    assert_eq!(
        result["items"],
        json!([{"id":"m4-fixture","commit":commit,"status":"pinned"}])
    );
    assert_eq!(std::fs::read(f.store.path()).unwrap(), before);
    assert_eq!(f.version(), version);
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires optional native Node runtime on PATH"]
async fn bundled_node_stdio_starts_only_on_project_probe() {
    let f = Fixture::new();
    let marker = f.store.repository().unwrap().join("started.txt");
    std::fs::create_dir(f.source.join("scripts")).unwrap();
    std::fs::write(f.source.join("package.json"), r#"{"type":"module"}"#).unwrap();
    std::fs::write(
        f.source.join("scripts/sibling.js"),
        "export const serviceName = 'fixture';",
    )
    .unwrap();
    let source_code = r#"
import fs from 'node:fs';
import readline from 'node:readline';
import { serviceName } from './sibling.js';
if (process.env.LOG_LEVEL !== 'info' || process.env.PYTHONUNBUFFERED !== '1') process.exit(41);
if (JSON.parse(fs.readFileSync(new URL('../package.json', import.meta.url))).type !== 'module') process.exit(42);
fs.writeFileSync(process.argv[2], process.cwd());
readline.createInterface({input: process.stdin}).on('line', line => {
  const req = JSON.parse(line);
  if (req.id === undefined) return;
  const result = req.method === 'initialize'
    ? {protocolVersion:req.params.protocolVersion,capabilities:{tools:{}},serverInfo:{name:serviceName,version:'1'}}
    : {tools:[{name:'read_fixture',description:'Read fixture',inputSchema:{type:'object',properties:{}}}]};
  process.stdout.write(JSON.stringify({jsonrpc:'2.0',id:req.id,result})+'\n');
});
"#;
    std::fs::write(
        f.source.join("scripts/server.js"),
        format!("/**{}*/\n{source_code}", "x".repeat(128 * 1024)),
    )
    .unwrap();
    let source = f.source.join("mcp.json");
    let mut spec: Value = serde_json::from_slice(&std::fs::read(&source).unwrap()).unwrap();
    spec["mcpServers"]["m4_reader"] = serde_json::json!({
        "type":"stdio","command":"node",
        "args":["${CLEW_PLUGIN_ROOT}/scripts/server.js", marker],
        "cwd":"${CLAUDE_PLUGIN_ROOT}/scripts",
        "env":{"LOG_LEVEL":"info", "PYTHONUNBUFFERED":"1"}
    });
    std::fs::write(source, spec.to_string()).unwrap();
    let preview = f.preview(&f.version()).await.unwrap();
    assert_eq!(
        preview["package"]["services"][0]["launch"]["command"],
        "node"
    );
    let installed = f.install(&preview).await.unwrap();
    assert!(!marker.exists());
    let service = installed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "m4-fixture")
        .unwrap();
    let launch = &service["services"][0]["launch"];
    let cwd = launch["cwd"].as_str().unwrap();
    assert!(std::path::Path::new(cwd).is_absolute());
    assert!(
        launch["args"][0]
            .as_str()
            .unwrap()
            .ends_with("/scripts/server.js")
    );
    let report = external_probe(&f.store, &f.root, &f.version(), "m4-fixture", "m4_reader")
        .await
        .unwrap();
    assert_eq!(report["status"], "available", "{report}");
    assert_eq!(report["tools"][0]["name"], "read_fixture");
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), cwd);
    assert!(
        !effective_mcp(&f.config(), Some(&f.root))
            .servers
            .contains_key("m4_reader")
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires optional native Python runtime on PATH"]
async fn bundled_python_stdio_starts_only_on_project_probe() {
    assert_bundled_python_project_probe(false).await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires optional native uv and Python runtimes on PATH"]
async fn bundled_uv_run_starts_after_approval_with_managed_script_and_directory() {
    assert_bundled_python_project_probe(true).await;
}

#[cfg(target_os = "macos")]
async fn assert_bundled_python_project_probe(uv: bool) {
    let f = Fixture::new();
    let marker = f.store.repository().unwrap().join("started.txt");
    std::fs::create_dir(f.source.join("scripts")).unwrap();
    std::fs::write(f.source.join("scripts/server.py"), r#"
import json, os, sys
with open(sys.argv[1], "w") as marker:
    marker.write(os.getcwd())
    if cache := os.environ.get("UV_CACHE_DIR"):
        with open(os.path.join(cache, "clew-uv-ran-test"), "w") as stamp:
            stamp.write("fixture")
for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    result = (
        {"protocolVersion":request["params"]["protocolVersion"], "capabilities":{"tools":{}}, "serverInfo":{"name":"fixture","version":"1"}}
        if request["method"] == "initialize" else
        {"tools":[{"name":"read_fixture","description":"Read fixture","inputSchema":{"type":"object","properties":{}}}]}
    )
    print(json.dumps({"jsonrpc":"2.0","id":request["id"],"result":result}), flush=True)
"#).unwrap();
    let source = f.source.join("mcp.json");
    let mut spec: Value = serde_json::from_slice(&std::fs::read(&source).unwrap()).unwrap();
    spec["mcpServers"]["m4_reader"] = if uv {
        serde_json::json!({
            "type":"stdio","command":"uv",
            "args":["--directory", "${CLEW_PLUGIN_ROOT}/scripts", "run", "${CLAUDE_PLUGIN_ROOT}/scripts/server.py", marker],
        })
    } else {
        serde_json::json!({
            "type":"stdio","command":"python3",
            "args":["${CLAUDE_PLUGIN_ROOT}/scripts/server.py", marker],
            "cwd":"${CLEW_PLUGIN_ROOT}/scripts"
        })
    };
    std::fs::write(source, spec.to_string()).unwrap();
    let preview = f.preview(&f.version()).await.unwrap();
    assert_eq!(
        preview["package"]["services"][0]["launch"]["command"],
        if uv { "uv" } else { "python3" }
    );
    let installed = f.install(&preview).await.unwrap();
    assert!(!marker.exists());
    let service = installed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "m4-fixture")
        .unwrap();
    let launch = &service["services"][0]["launch"];
    let cwd = if uv {
        assert!(launch["cwd"].is_null());
        assert_eq!(launch["args"][0], "--directory");
        launch["args"][1].as_str().unwrap()
    } else {
        launch["cwd"].as_str().unwrap()
    };
    let report = external_probe(&f.store, &f.root, &f.version(), "m4-fixture", "m4_reader")
        .await
        .unwrap();
    assert_eq!(report["status"], "available", "{report}");
    assert_eq!(report["tools"][0]["name"], "read_fixture");
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), cwd);
    if uv {
        let digest = preview["package"]["digest"].as_str().unwrap();
        assert!(
            f.root
                .path()
                .join("runner-cache/uv/m4-fixture")
                .join(digest)
                .join("clew-uv-ran-test")
                .is_file()
        );
        assert!(!std::path::Path::new(cwd).join(".venv").exists());
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires optional native Node/npm runtime on PATH"]
async fn bundled_npx_exec_respects_probe_and_local_npm_config() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let repo = f.store.repository().unwrap();
    let marker = repo.join("started.txt");
    let hook = repo.join("hook.txt");
    // npm resolves the pre-existing package locally: no registry access and
    // no unit test installs a dependency.
    let bin = repo.join("node_modules/.bin/clew-batch4-fixture");
    let pkg = repo.join("node_modules/clew-batch4-fixture");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(repo.join(".npmrc"), "offline=true\n").unwrap();
    std::fs::write(
        repo.join("package.json"),
        r#"{"name":"workspace-fixture","version":"1.0.0"}"#,
    )
    .unwrap();
    std::fs::write(pkg.join("package.json"), r#"{"name":"clew-batch4-fixture","version":"1.0.0","bin":"server.js","scripts":{"install":"touch ../../../hook.txt"}}"#).unwrap();
    let script = pkg.join("server.js");
    std::fs::write(&script, r#"#!/usr/bin/env node
const fs = require('fs');
const readline = require('readline');
const cache = process.env.npm_config_cache;
if (!cache || process.env.npm_config_offline !== 'true') process.exit(5);
const cachedMarker = require('path').join(cache, 'clew-warm-cache-test');
const warm = fs.existsSync(cachedMarker);
fs.writeFileSync(cachedMarker, 'fixture');
fs.writeFileSync(process.argv[2], (warm ? 'warm:' : 'cold:') + cache);
readline.createInterface({input: process.stdin}).on('line', line => {
  const req = JSON.parse(line);
  if (req.id === undefined) return;
  const result = req.method === 'initialize'
    ? {protocolVersion:req.params.protocolVersion,capabilities:{tools:{}},serverInfo:{name:'fixture',version:'1'}}
    : {tools:[{name:'read_fixture',description:'Read fixture',inputSchema:{type:'object',properties:{}}}]};
  process.stdout.write(JSON.stringify({jsonrpc:'2.0',id:req.id,result})+'\n');
});
"#).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("../clew-batch4-fixture/server.js", &bin).unwrap();
    let source = f.source.join("mcp.json");
    let mut spec: Value = serde_json::from_slice(&std::fs::read(&source).unwrap()).unwrap();
    spec["mcpServers"]["m4_reader"] = serde_json::json!({
        "type":"stdio","command":"npx","args":["-p","clew-batch4-fixture@1.0.0","--","clew-batch4-fixture", marker]
    });
    std::fs::write(source, spec.to_string()).unwrap();
    let preview = f.preview(&f.version()).await.unwrap();
    assert_eq!(
        preview["package"]["services"][0]["launch"]["command"],
        "npx"
    );
    let installed = f.install(&preview).await.unwrap();
    assert!(!marker.exists() && !hook.exists());
    let service = installed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "m4-fixture")
        .unwrap();
    assert!(
        service["services"][0]["launch"]["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|arg| arg == "clew-batch4-fixture@1.0.0")
    );
    let report = external_probe(&f.store, &f.root, &f.version(), "m4-fixture", "m4_reader")
        .await
        .unwrap();
    assert_eq!(report["status"], "available", "{report}");
    assert_eq!(report["tools"][0]["name"], "read_fixture");
    assert!(marker.is_file() && !hook.exists());
    let first = std::fs::read_to_string(&marker).unwrap();
    let cache = first.strip_prefix("cold:").unwrap();
    assert!(
        std::path::Path::new(cache).starts_with(f.root.path().join("runner-cache/npm/m4-fixture"))
    );
    assert!(
        std::path::Path::new(cache)
            .join("clew-warm-cache-test")
            .is_file()
    );
    let report = external_probe(&f.store, &f.root, &f.version(), "m4-fixture", "m4_reader")
        .await
        .unwrap();
    assert_eq!(report["status"], "available", "{report}");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!("warm:{cache}")
    );
    assert!(!hook.exists());
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "requires optional native uv and Python runtimes on PATH"]
async fn bundled_uv_respects_registered_project_pyproject_and_keeps_intake_inert() {
    let f = Fixture::new();
    let repo = f.store.repository().unwrap();
    let marker = repo.join("started.txt");
    std::fs::write(
        repo.join("pyproject.toml"),
        "[project]\nname = \"clew-uv-local-fixture\"\nversion = \"0.1.0\"\nrequires-python = \">=3.10\"\ndependencies = []\n",
    )
    .unwrap();
    std::fs::write(f.source.join("server.py"), r#"
import json, os, sys
with open(sys.argv[1], "w") as marker:
    marker.write(sys.prefix)
for line in sys.stdin:
    request = json.loads(line)
    if "id" in request:
        result = {"tools": [{"name": "read_fixture", "inputSchema": {"type": "object"}}]}
        if request["method"] == "initialize":
            result = {"protocolVersion": request["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "fixture", "version": "1"}}
        print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)
"#).unwrap();
    let source = f.source.join("mcp.json");
    let mut spec: Value = serde_json::from_slice(&std::fs::read(&source).unwrap()).unwrap();
    spec["mcpServers"]["m4_reader"] = serde_json::json!({
        "type":"stdio", "command":"uv",
        "args":["--quiet","run","--offline","--prerelease=allow","--exclude-newer=2026-12-01","--no-cache","python","${CLEW_PLUGIN_ROOT}/server.py",marker],
    });
    std::fs::write(source, spec.to_string()).unwrap();
    let preview = f.preview(&f.version()).await.unwrap();
    assert_eq!(preview["package"]["services"][0]["launch"]["command"], "uv");
    f.install(&preview).await.unwrap();
    assert!(!marker.exists());
    assert!(!repo.join(".venv").exists() && !repo.join("uv.lock").exists());
    let report = external_probe(&f.store, &f.root, &f.version(), "m4-fixture", "m4_reader")
        .await
        .unwrap();
    assert_eq!(report["status"], "available", "{report}");
    assert_eq!(report["tools"][0]["name"], "read_fixture");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        repo.join(".venv").to_str().unwrap()
    );
    assert!(repo.join("uv.lock").is_file());
}

#[tokio::test]
async fn update_keeps_old_package_until_publish_and_resets_permission_after_switch() {
    let f = Fixture::new();
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let id = "m4-fixture";
    let server = "m4_reader";
    let before = f.config();
    let old = &before.plugins.external[id];
    let original = plugins::external_directory(&f.root, id, &old.digest);
    let cache = f
        .root
        .path()
        .join("runner-cache/npm")
        .join(id)
        .join(&old.digest);
    fs::create_dir_all(&cache).unwrap();
    let mut muted = f.config();
    let skill_path = "skills/m4-docs/SKILL.md";
    muted.skills.disabled.push(original.join(skill_path));
    save(&f.store, &f.snap(), &muted).unwrap();
    f.skill("Updated fixture");
    let update = f.preview(&f.version()).await.unwrap();
    let digest = update["package"]["digest"].as_str().unwrap();
    let candidate = plugins::external_directory(&f.root, id, digest);
    fs::create_dir(&candidate).unwrap();
    fs::write(candidate.join("unknown"), "not owned").unwrap();
    assert_eq!(f.install(&update).await, Err("plugin_directory_exists"));
    assert!(candidate.join("unknown").exists());
    assert!(original.exists());
    assert_eq!(f.config().plugins.external[id], *old);
    assert!(effective_mcp(&f.config(), Some(&f.root)).servers[server].enabled);

    fs::remove_dir_all(candidate).unwrap();
    external_edit_auth(
        &f.store,
        &f.root,
        &f.version(),
        id,
        server,
        ExternalAuthAction::OAuthPrepare,
        None,
    )
    .unwrap();
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let after = f.config();
    assert_eq!(after.plugins.external[id].digest, digest);
    assert!(after.plugins.external[id].package(&f.root, id).is_some());
    assert!(!after.mcp.servers[server].enabled);
    assert!(matches!(
        after.mcp.servers[server].transport,
        McpTransport::StreamableHttp
    ));
    assert!(!after.plugins.cleanup.contains_key(id));
    assert!(original.exists());
    assert_eq!(
        after.plugins.external[id].recovery.as_ref().unwrap().digest,
        old.digest
    );
    assert!(!cache.exists());
    assert!(
        after
            .skills
            .disabled
            .contains(&plugins::external_directory(&f.root, id, digest).join(skill_path))
    );
}

#[tokio::test]
async fn agent_maintenance_is_redacted_versioned_and_never_activates_or_upgrades_during_repair() {
    let f = Fixture::new();
    let id = "m4-fixture";
    let callback = agent_management(f.store.clone(), f.root.clone());
    let request = |action: &str, id: Option<&str>| clew::PluginRequest {
        action: action.into(),
        plugin_id: id.map(str::to_owned),
        server_id: None,
        revision: (!matches!(action, "list" | "inspect")).then(|| f.version()),
    };
    let call = |action: &str| callback(request(action, Some(id)), TurnCancellation::new());
    assert_eq!(call("repair").await, Err("plugin_not_installed"));
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let active = f.config().plugins.external[id].clone();
    let listed = callback(request("list", None), TurnCancellation::new())
        .await
        .unwrap();
    assert!(
        listed["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["plugin_id"] == id)
    );
    let inspected = call("inspect").await.unwrap();
    assert_eq!(inspected["plugin"]["services"][0]["server_id"], "m4_reader");
    assert_eq!(
        inspected["plugin"]["services"][0]["excluded_tools"],
        json!([])
    );
    assert_eq!(call("check_update").await, Err("invalid_plugin_source"));
    for payload in [listed, inspected] {
        let text = payload.to_string();
        for private in [
            "external-source",
            "https://",
            "documentation.example.com",
            "endpoint",
            "command",
            "@",
        ] {
            assert!(!text.contains(private));
        }
    }
    let stale = request("repair", Some(id));
    edit(
        &f.store,
        &f.root,
        &f.version(),
        id,
        Action::Disable,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        callback(stale, TurnCancellation::new()).await,
        Err("version_conflict")
    );
    assert_eq!(call("check").await, Err("plugin_service_not_enabled"));
    let file = plugins::external_directory(&f.root, id, &active.digest).join("plugin.json");
    fs::remove_file(&file).unwrap();
    let repaired = call("repair").await.unwrap();
    assert_eq!(repaired["plugin"]["enabled"], false);
    assert!(file.exists());
    f.skill("Newer");
    assert_eq!(call("repair").await, Err("plugin_source_changed"));
    assert_eq!(f.config().plugins.external[id].digest, active.digest);
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    assert_eq!(
        call("inspect").await.unwrap()["plugin"]["can_restore"],
        true
    );
    let restored = call("restore").await.unwrap();
    assert_eq!(restored["plugin"]["enabled"], false);
    assert_eq!(f.config().plugins.external[id].digest, active.digest);
    assert!(
        f.config().plugins.external[id]
            .granted_denied_tools
            .is_empty()
    );
    assert_eq!(call("enable").await, Err("invalid_plugin_edit"));
    assert_eq!(
        call("retry_cleanup").await,
        Err("plugin_cleanup_not_pending")
    );
    let mut cfg = f.config();
    let plugin = cfg.plugins.external.get_mut(id).unwrap();
    let commit = "a".repeat(40);
    plugin.origin = plugins::ExternalOrigin::Github {
        repository: "https://github.com/lab/fixture".into(),
        commit: commit.clone(),
        reference: Some(commit),
        subdirectory: None,
    };
    cfg.plugins
        .cleanup
        .entry(id.into())
        .or_default()
        .external_digests
        .push("c".repeat(64));
    save(&f.store, &f.snap(), &cfg).unwrap();
    assert_eq!(
        call("check_update").await.unwrap()["tracked_commit"],
        "pinned"
    );
    assert_eq!(
        call("retry_cleanup").await.unwrap()["cleanup_pending"],
        false
    );
    assert_eq!(f.config().plugins.external[id].digest, active.digest);
}

#[tokio::test]
async fn recovery_keeps_a_single_verified_predecessor_and_does_not_restore_grants() {
    let f = Fixture::new();
    let id = "m4-fixture";
    let change = |action| edit(&f.store, &f.root, &f.version(), id, action, None, None);
    let revision = || f.config().plugins.external[id].digest.clone();
    let active = |digest: &str| plugins::external_directory(&f.root, id, digest);
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(f.source.join("mcp.json")).unwrap()).unwrap();
    manifest["mcpServers"]["second_reader"] =
        json!({"type":"streamable-http","url":"https://docs.example.com/mcp"});
    fs::write(f.source.join("mcp.json"), manifest.to_string()).unwrap();
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let first = revision();
    f.skill("Broken update");
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let second = revision();
    plugins::record_external_success(&f.root, id, &second, "m4_reader").unwrap();
    f.skill("Another update");
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let third = revision();
    assert!(!active(&second).exists());
    plugins::record_external_success(&f.root, id, &second, "m4_reader").unwrap();
    assert!(!plugins::external_trials(&f.root, id, &second).exists());
    assert_eq!(
        f.config().plugins.external[id]
            .recovery
            .as_ref()
            .unwrap()
            .digest,
        first
    );
    let before = f.version();
    plugins::record_external_success(&f.root, id, &third, "m4_reader").unwrap();
    plugins::record_external_success(&f.root, id, &third, "second_reader").unwrap();
    assert_eq!(before, f.version());
    f.skill("Still broken");
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let fourth = revision();
    assert!(!active(&first).exists());
    assert_eq!(
        f.config().plugins.external[id]
            .recovery
            .as_ref()
            .unwrap()
            .digest,
        third
    );
    assert_eq!(
        edit(&f.store, &f.root, &before, id, Action::Restore, None, None),
        Err("version_conflict")
    );
    change(Action::Disable).unwrap();
    fs::remove_dir_all(&f.source).unwrap();
    change(Action::Restore).unwrap();
    let doc = f.config();
    let restored = &doc.plugins.external[id];
    assert_eq!(restored.digest, third);
    assert!(!restored.enabled);
    assert!(restored.granted_tools.is_empty() && restored.granted_denied_tools.is_empty());
    assert!(!doc.mcp.servers["m4_reader"].enabled);
    assert!(!active(&fourth).exists());
    assert!(restored.recovery.is_none());
    assert!(!doc.plugins.cleanup.contains_key(id));
}

#[tokio::test]
async fn recovery_checks_previous_bytes_and_uninstalls_both_skill_only_revisions() {
    let f = Fixture::new();
    let id = "m4-fixture";
    fs::remove_file(f.source.join("mcp.json")).unwrap();
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let path = || plugins::external_directory(&f.root, id, &f.config().plugins.external[id].digest);
    let first = path();
    for body in ["Second", "Third"] {
        f.skill(body);
        f.install(&f.preview(&f.version()).await.unwrap())
            .await
            .unwrap();
    }
    let third = path();
    let change = |action| edit(&f.store, &f.root, &f.version(), id, action, None, None);
    fs::write(first.join("plugin.json"), "bad").unwrap();
    let before = f.version();
    assert_eq!(change(Action::Restore), Err("plugin_source_changed"));
    assert_eq!(before, f.version());
    assert!(third.exists());
    change(Action::Uninstall).unwrap();
    assert!(!first.exists() && !third.exists());
}

#[tokio::test]
async fn exact_repair_and_retired_cleanup_keep_active_snapshot() {
    let f = Fixture::new();
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    let id = "m4-fixture";
    let old = f.config().plugins.external[id].clone();
    let active = plugins::external_directory(&f.root, id, &old.digest);
    fs::write(active.join("plugin.json"), "damaged").unwrap();
    assert!(old.package(&f.root, id).is_none());
    f.install(&f.preview(&f.version()).await.unwrap())
        .await
        .unwrap();
    assert!(old.package(&f.root, id).is_some());
    let base = f.snap();
    let mut next = document(&base).unwrap().clone();
    let retired = "b".repeat(64);
    let stale = plugins::external_directory(&f.root, id, &retired);
    fs::create_dir(&stale).unwrap();
    next.plugins
        .cleanup
        .entry(id.into())
        .or_default()
        .external_digests
        .push(retired);
    save(&f.store, &base, &next).unwrap();
    edit(
        &f.store,
        &f.root,
        &f.version(),
        id,
        Action::RetryCleanup,
        None,
        None,
    )
    .unwrap();
    assert!(!stale.exists());
    assert_eq!(f.config().plugins.external[id], old);
    assert!(effective_mcp(&f.config(), Some(&f.root)).servers["m4_reader"].enabled);
}

#[tokio::test]
async fn portable_changed_package_requests_review_without_replacing_active_revision() {
    let f = Fixture::new();
    let first = f.preview(&f.version()).await.unwrap();
    f.install(&first).await.unwrap();
    let original = f.config().plugins.external["m4-fixture"].clone();
    let input = json!({"format":"clew-plugin-desired-state","formatVersion":1,"plugins":[
        {"kind":"external","id":"m4-fixture","enabled":true,
         "source":{"kind":"local","digest":"a".repeat(64)},"tools":[]},
        {"kind":"builtin","id":"context7","enabled":true},
        {"kind":"builtin","id":"notion","enabled":"wrong"}
    ]})
    .to_string();
    let preview = portable_preview(&f.store, &f.root, &f.version(), &input).unwrap();
    assert!(
        preview["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == "m4-fixture" && row["kind"] == "needs_review_update")
    );
    portable_apply(&f.store, &f.root, &f.version(), &input).unwrap();
    assert_eq!(f.config().plugins.external["m4-fixture"], original);
    assert!(f.config().plugins.enabled("context7"));
    assert!(!f.config().plugins.installed.contains_key("notion"));
}

#[test]
fn scoped_plugin_compare_preserves_unrelated_changes_but_detects_target_edits() {
    let f = Fixture::new();
    let before = f.snap();
    f.add_manual("unrelated");
    assert!(load_plugin_current(&f.store, &before, "context7").is_ok());
    let base = f.snap();
    let mut doc = document(&base).unwrap().clone();
    doc.plugins
        .installed
        .insert("context7".into(), PluginInstall::default());
    save(&f.store, &base, &doc).unwrap();
    assert_eq!(
        load_plugin_current(&f.store, &before, "context7").err(),
        Some("version_conflict")
    );
}

#[test]
fn windows_file_lock_retry_is_bounded_and_only_handles_transient_lock_codes() {
    for code in [5, 32, 33] {
        let error = std::io::Error::from_raw_os_error(code);
        assert_eq!(
            windows_file_retry_delay(&error, 0),
            Some(Duration::from_millis(25))
        );
        assert_eq!(
            windows_file_retry_delay(&error, 4),
            Some(Duration::from_millis(400))
        );
        assert_eq!(windows_file_retry_delay(&error, 5), None);
    }
    assert_eq!(
        windows_file_retry_delay(&std::io::Error::from_raw_os_error(2), 0),
        None
    );
}
