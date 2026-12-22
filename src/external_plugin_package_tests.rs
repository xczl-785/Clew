use super::*;
use serde_json::json;

fn write(root: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "plugin.json",
        serde_json::to_vec(&json!({
            "$schema": MANIFEST, "name": "example.viewer", "description": "Public data reader",
            "extensions": { "com.example.host": { "ignored": true } }
        }))
        .unwrap(),
    );
    write(
        root.path(),
        "skills/read-data/SKILL.md",
        "---\nname: read-data\ndescription: How to read public data.\n---\n# Example\n",
    );
    root
}
fn origin(path: &Path) -> PackageOrigin {
    PackageOrigin::Local { path: path.into() }
}
fn mcp(root: &Path, value: serde_json::Value) {
    write(
        root,
        "mcp.json",
        serde_json::to_vec(&json!({ "$schema": MCP, "mcpServers": value })).unwrap(),
    );
}

#[tokio::test]
async fn local_reader_independent_skills_and_reviewable_server_capabilities() {
    let root = fixture();
    let p = root.path();
    mcp(
        p,
        json!({
            "reader": { "type":"streamable-http", "url":"https://example.com/mcp" },
            "old": { "type":"sse", "url":"https://example.com/sse" },
            "local": { "type":"stdio", "command":"./scripts/do-not-run",
                "args":["inert-argument"], "env":{"LOCAL_CONFIG":"inert-environment"} }
        }),
    );
    write(
        p,
        "skills/read-data/scripts/do-not-run",
        "#!/bin/sh\nexit 9\n",
    );
    write(
        p,
        "skills/read-data/agents/openai.yaml",
        "policy: {allow_implicit_invocation: true}",
    );
    write(p, "skills/read-data/references/use.md", "Read only");
    let source = PackageSource::Local { path: p.into() };
    let data = inspect(&source, false).await.unwrap();
    assert_eq!(data.id, "example.viewer");
    assert_eq!(data.skills[0].name, "read-data");
    assert_eq!(
        data.servers[0].blocked_reason,
        Some(BlockedReason::LocalCommand)
    );
    assert_eq!(data.servers[0].endpoint, None);
    assert_eq!(
        data.servers[1].blocked_reason,
        Some(BlockedReason::LegacyTransport)
    );
    assert_eq!(
        data.servers[2].endpoint.as_deref(),
        Some("https://example.com/mcp")
    );
    assert_eq!(data.servers[2].auth, DeclaredAuth::DiscoverAtConnection);
    assert!(valid_digest(&data.digest));
    assert_eq!(data.files.len(), 4);
    assert!(
        data.files
            .contains_key("skills/read-data/references/use.md")
    );
    let staged_mcp = std::str::from_utf8(&data.files["mcp.json"]).unwrap();
    for literal in [
        "do-not-run",
        "LOCAL_CONFIG",
        "inert-environment",
        "inert-argument",
    ] {
        assert!(!staged_mcp.contains(literal));
    }
    let saved = tempfile::tempdir().unwrap();
    for (name, bytes) in &data.files {
        write(saved.path(), name, bytes);
    }
    let reloaded = read_installed(saved.path(), data.origin.clone()).unwrap();
    assert_eq!(reloaded.digest, data.digest);
    write(
        saved.path(),
        "skills/read-data/references/use.md",
        "Not identical",
    );
    assert_ne!(
        read_installed(saved.path(), data.origin).unwrap().digest,
        data.digest
    );
}

#[test]
fn malformed_manifest_and_duplicate_server_objects_fail_closed() {
    let root = fixture();
    let p = root.path();
    write(
        p,
        "mcp.json",
        format!(
            r#"{{"$schema":"{MCP}","mcpServers":{{"read":{{"type":"streamable-http","url":"https://example.com"}},"read":{{"type":"streamable-http","url":"https://another.example"}}}}}}"#
        ),
    );
    assert_eq!(
        read_installed(p, origin(p)),
        Err(IntakeError::InvalidPackage)
    );
    write(
        p,
        "plugin.json",
        format!(r#"{{"$schema":"{MANIFEST}","name":"example","name":"duplicate"}}"#),
    );
    assert_eq!(
        read_installed(p, origin(p)),
        Err(IntakeError::InvalidPackage)
    );
    for id in ["CON", "nul.data", "com1", "a..b", "a--b", "a/b", "a."] {
        assert!(!valid_plugin_id(id));
    }
    for name in ["*", "foo*", "alice/owner"] {
        assert!(!valid_tool(name));
    }
    write(
        p,
        "plugin.json",
        format!(r#"{{"$schema":"{MANIFEST}","name":"example","description":null}}"#),
    );
    assert_eq!(
        read_installed(p, origin(p)),
        Err(IntakeError::InvalidPackage)
    );
}
#[tokio::test]
async fn authority_secrets_not_admitted_and_relative_stdio_paths_checked() {
    let root = fixture();
    let p = root.path();
    for value in [
        json!({ "type": "streamable-http", "url":"https://user:token@example.com/mcp" }),
        json!({ "type": "streamable-http", "url":"https://example.com/mcp?secret=literal" }),
        json!({ "type": "streamable-http", "url":"https://example.com/mcp", "headers":{"Authorization":"Bearer literal"} }),
        json!({ "type": "streamable-http", "url":"https://example.com/mcp", "headers":{"x-public":"a","X-PUBLIC":"b"} }),
    ] {
        mcp(p, json!({"reader":value}));
        assert_eq!(
            read_installed(p, origin(p)),
            Err(IntakeError::InvalidPackage)
        );
    }
    mcp(
        p,
        json!({"reader":{ "type":"stdio", "command":"./a/../outside" }}),
    );
    assert_eq!(read_installed(p, origin(p)), Err(IntakeError::UnsafePath));
    mcp(
        p,
        json!({"reader":{ "type":"streamable-http", "url":"https://example.com/mcp", "headers":{"x-public":"do not display"} }}),
    );
    let package = inspect(&PackageSource::Local { path: p.into() }, false)
        .await
        .unwrap();
    assert_eq!(
        package.servers[0].blocked_reason,
        Some(BlockedReason::CustomHeaders)
    );
    assert!(
        !serde_json::to_string(&package.servers)
            .unwrap()
            .contains("do not display")
    );
    assert!(
        !std::str::from_utf8(&package.files["mcp.json"])
            .unwrap()
            .contains("do not display")
    );
    assert_eq!(
        read_installed(p, origin(p)),
        Err(IntakeError::SourceChanged)
    );
    write(p, "mcp.json", &package.files["mcp.json"]);
    assert_eq!(read_installed(p, origin(p)).unwrap().digest, package.digest);
}
#[cfg(unix)]
#[test]
fn real_symlinks_and_hard_links_cannot_escape_the_package() {
    use std::os::unix::fs::symlink;
    let root = fixture();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "private.txt", "synthetic private sentinel");
    let path = root.path().join("skills/read-data/references");
    fs::create_dir_all(&path).unwrap();
    let link = path.join("alias.txt");
    symlink(outside.path().join("private.txt"), &link).unwrap();
    assert_eq!(
        read_installed(root.path(), origin(root.path())),
        Err(IntakeError::UnsafePath)
    );
    fs::remove_file(&link).unwrap();
    fs::hard_link(outside.path().join("private.txt"), &link).unwrap();
    assert_eq!(
        read_installed(root.path(), origin(root.path())),
        Err(IntakeError::UnsafePath)
    );
}
#[test]
fn github_tree_checks_modes_collision_and_inventory_limits_before_blob_reads() {
    let entry = |path: &str, mode: &str, size| GitEntry {
        path: path.into(),
        mode: mode.into(),
        kind: "blob".into(),
        sha: "a".repeat(40),
        size: Some(size),
    };
    let tree = |tree, truncated| GitTree {
        sha: "a".repeat(40),
        tree,
        truncated,
    };
    for path in [
        "skills/read/../private.txt",
        "skills/read/references/aux.txt",
        "skills/read/references/a\\b.txt",
    ] {
        assert!(matches!(
            selected_git_entries(tree(vec![entry(path, "100644", 1)], false)),
            Err(IntakeError::UnsafePath)
        ));
    }
    assert!(matches!(
        selected_git_entries(tree(
            vec![entry("skills/read/SKILL.md", "120000", 4)],
            false
        )),
        Err(IntakeError::UnsafePath)
    ));
    assert!(matches!(
        selected_git_entries(tree(vec![entry("plugin.json", "100644", FILE + 1)], false)),
        Err(IntakeError::PackageTooLarge)
    ));
    assert!(matches!(
        selected_git_entries(tree(Vec::new(), true)),
        Err(IntakeError::PackageTooLarge)
    ));
    assert!(matches!(
        selected_git_entries(tree(
            vec![
                entry("plugin.json", "100644", 1),
                entry("PLUGIN.JSON", "100644", 1)
            ],
            false
        )),
        Err(IntakeError::UnsafePath)
    ));
    assert_eq!(
        git_blob_digest(b"hello\n"),
        "ce013625030ba8dba906f756967f9e9ca394464a"
    );
}

#[tokio::test]
async fn restricted_network_never_constructs_a_github_or_registry_fetch() {
    assert_eq!(
        inspect(
            &PackageSource::Github {
                repository: "https://github.com/demo/inspect".into(),
                reference: None
            },
            false
        )
        .await,
        Err(IntakeError::NetworkDenied)
    );
    assert_eq!(
        registry(
            "https://raw.githubusercontent.com/demo/inspect/main/index.json",
            false
        )
        .await,
        Err(IntakeError::NetworkDenied)
    );
}
#[tokio::test]
async fn revocation_between_validation_and_dispatch_prevents_network() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let checked = AtomicUsize::new(0);
    let source = PackageSource::Github {
        repository: "https://github.com/demo/inspect".into(),
        reference: None,
    };
    assert_eq!(
        inspect_with_network_gate(&source, || checked.fetch_add(1, Ordering::SeqCst) == 0).await,
        Err(IntakeError::NetworkDenied)
    );
    assert_eq!(checked.swap(0, Ordering::SeqCst), 2);
    assert_eq!(
        registry_with_network_gate(
            "https://raw.githubusercontent.com/demo/inspect/main/index.json",
            || checked.fetch_add(1, Ordering::SeqCst) == 0
        )
        .await,
        Err(IntakeError::NetworkDenied)
    );
    assert_eq!(checked.load(Ordering::SeqCst), 2);
}
#[test]
fn registry_and_url_routes_only_pick_fixed_public_github_hosts() {
    let (repo, reference) =
        github_source("https://github.com/Org/Pkg/tree/release%2Fone", None).unwrap();
    assert_eq!(reference, "release/one");
    assert_eq!(repo.canonical(), "https://github.com/org/pkg");
    assert_eq!(
        repo.api(&["commits", &reference]).as_str(),
        "https://api.github.com/repos/org/pkg/commits/release%2Fone"
    );
    assert_eq!(
        registry_url("https://github.com/org/pkg/blob/main/index.json")
            .unwrap()
            .as_str(),
        "https://raw.githubusercontent.com/org/pkg/main/index.json"
    );
    for source in [
        "https://github.com@other.invalid/org/pkg",
        "https://github.com/org/../pkg",
        "https://github.com/org/pkg?token=secret",
        "https://github.com:443/org/pkg",
    ] {
        assert!(github_source(source, None).is_err(), "{source}");
    }
    let data = br#"{"version":1,"plugins":[{"id":"my-plugin","repository":"https://github.com/Org/Pkg.git","reference":"v1"}]}"#;
    assert_eq!(
        parse_registry(data).unwrap()[0].repository,
        "https://github.com/org/pkg"
    );
    let bad = br#"{"version":1,"plugins":[{"id":"my-plugin","repository":"https://private.invalid/org/pkg"}]}"#;
    assert_eq!(parse_registry(bad), Err(IntakeError::InvalidRegistry));
}

#[tokio::test]
#[ignore = "Explicit public GitHub read of the publisher's pinned v1.0 example; no install or probe"]
async fn github_publisher_v1_really_reads_exact_pinned_package() {
    let sha = "8ecba107a5f2b2727d4a9c5c9ba53cc846d8d2bf";
    let source = PackageSource::Github {
        repository: "https://github.com/agentplugins/agent-plugins-example".into(),
        reference: Some(sha.into()),
    };
    let package = inspect(&source, true).await.unwrap();
    assert_eq!(package.id, "agent-plugins-example");
    assert!(!package.skills.is_empty());
    assert_eq!(
        package.origin,
        PackageOrigin::Github {
            repository: "https://github.com/agentplugins/agent-plugins-example".into(),
            commit: sha.into()
        }
    );
    assert!(valid_digest(&package.digest));
}

#[test]
fn managed_stdio_round_trips_without_exposing_arguments_in_metadata() {
    use crate::mcp::{McpConfig, McpOwner, McpServerConfig, McpTransport};
    let root = fixture();
    let command = if cfg!(windows) {
        "C:/fixture/service.exe"
    } else {
        "/usr/local/bin/service"
    };
    mcp(
        root.path(),
        json!({
            "local":{"type":"stdio","command":command,"args":["--serve"],"cwd":"./project","env":{"SERVICE_KEY":"${SERVICE_KEY}"}},
            "simple":{"type":"stdio","command":command}
        }),
    );
    let data = parse_package(
        origin(root.path()),
        read_local_files(root.path()).unwrap(),
        false,
    )
    .unwrap();
    let server = data.servers.iter().find(|s| s.id == "local").unwrap();
    assert_eq!(server.blocked_reason, None);
    assert_eq!(server.auth, DeclaredAuth::NotApplicable);
    assert!(!serde_json::to_string(server).unwrap().contains("--serve"));
    assert!(!format!("{server:?}").contains("--serve"));
    let config = server.stdio.as_ref().unwrap();
    assert_eq!(config.command, command);
    assert_eq!(config.args, ["--serve"]);
    assert_eq!(config.cwd.as_deref(), Some("project"));
    assert_eq!(config.env_vars, ["SERVICE_KEY"]);
    let saved = tempfile::tempdir().unwrap();
    for (name, bytes) in &data.files {
        write(saved.path(), name, bytes);
    }
    let reloaded = read_installed(saved.path(), data.origin.clone()).unwrap();
    assert_eq!(reloaded.digest, data.digest);
    assert_eq!(reloaded.servers, data.servers);
    let mut runtime = McpConfig {
        servers: BTreeMap::from([(
            "local".into(),
            McpServerConfig {
                denied_tools: None,
                owner: McpOwner::ExternalPlugin(data.id),
                enabled: true,
                url: String::new(),
                enabled_tools: vec!["lookup".into()],
                plugin_headers: None,
                allow_resources: false,
                transport: McpTransport::Stdio(config.clone()),
            },
        )]),
    };
    runtime.validate().unwrap();
    runtime.servers.get_mut("local").unwrap().allow_resources = true;
    assert!(runtime.validate().is_err());
}

#[test]
fn unsupported_stdio_declarations_stay_blocked_and_are_stripped() {
    let root = fixture();
    let command = if cfg!(windows) {
        "C:/fixture/service.exe"
    } else {
        "/usr/local/bin/service"
    };
    let shell = if cfg!(windows) {
        "C:/Windows/System32/cmd.exe"
    } else {
        "/bin/sh"
    };
    mcp(
        root.path(),
        json!({
            "plain":{"type":"stdio","command":command,"env":{"TOKEN":"private-value"}},
            "different":{"type":"stdio","command":command,"env":{"TOKEN":"${OTHER}"}},
            "reserved":{"type":"stdio","command":command,"env":{"PLUGIN_DATA":"${PLUGIN_DATA}"}},
            "path":{"type":"stdio","command":command,"env":{"PATH":"${PATH}"}},
            "variable":{"type":"stdio","command":command,"args":["${PLUGIN_ROOT}/script"]},
            "cwd":{"type":"stdio","command":command,"cwd":"${PLUGIN_DATA}"},
            "outside":{"type":"stdio","command":command,"cwd":"../outside"},
            "shell":{"type":"stdio","command":shell},
            "relative":{"type":"stdio","command":"node"}
        }),
    );
    let data = parse_package(
        origin(root.path()),
        read_local_files(root.path()).unwrap(),
        false,
    )
    .unwrap();
    for server in data.servers {
        assert_eq!(
            server.blocked_reason,
            Some(BlockedReason::LocalCommand),
            "{}",
            server.id
        );
        assert!(server.stdio.is_none());
    }
    let stored = std::str::from_utf8(&data.files["mcp.json"]).unwrap();
    for literal in [
        "private-value",
        "PLUGIN_DATA",
        "PLUGIN_ROOT",
        "OTHER",
        command,
        shell,
    ] {
        assert!(!stored.contains(literal));
    }
}
