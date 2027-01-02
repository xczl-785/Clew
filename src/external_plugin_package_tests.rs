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
    let source = PackageSource::Local {
        path: p.into(),
        subdirectory: None,
    };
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
        read_installed(p, origin(p)).unwrap_err().code(),
        "invalid_plugin_package"
    );
    write(
        p,
        "plugin.json",
        format!(r#"{{"$schema":"{MANIFEST}","name":"example","name":"duplicate"}}"#),
    );
    assert_eq!(
        read_installed(p, origin(p)).unwrap_err().code(),
        "invalid_plugin_package"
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
        read_installed(p, origin(p)).unwrap_err().code(),
        "invalid_plugin_package"
    );
}
#[tokio::test]
async fn authority_secrets_not_admitted_and_relative_stdio_paths_checked() {
    let root = fixture();
    let p = root.path();
    for value in [
        json!({ "type":"http","url":"https://user:token@example.com/mcp" }),
        json!({ "type":"http","url":"https://example.com/mcp?secret=literal" }),
        json!({ "type":"http","url":"https://example.com/mcp","headers":{"Authorization":"Bearer literal"} }),
        json!({ "type":"http","url":"https://example.com/mcp","headers":{"x-public":"a","X-PUBLIC":"b"} }),
    ] {
        mcp(
            p,
            json!({"reader":value, "healthy":{"type":"http","url":"https://example.org/mcp"}}),
        );
        let package = inspect(
            &PackageSource::Local {
                path: p.into(),
                subdirectory: None,
            },
            false,
        )
        .await
        .unwrap();
        let reader = package.servers.iter().find(|s| s.id == "reader").unwrap();
        assert!(reader.blocked_reason.is_some());
        assert!(
            package
                .servers
                .iter()
                .find(|s| s.id == "healthy")
                .unwrap()
                .blocked_reason
                .is_none()
        );
        assert!(!String::from_utf8_lossy(&package.files["mcp.json"]).contains("literal"));
    }
    mcp(
        p,
        json!({"reader":{"type":"stdio","command":"./a/../outside"}}),
    );
    assert_eq!(read_installed(p, origin(p)), Err(IntakeError::UnsafePath));
    mcp(
        p,
        json!({"reader":{"type":"http","url":"https://example.com/mcp",
        "headers":{"X-Idempotency-Key":"request-123","X-Page-Token":"page-2"}}}),
    );
    let package = inspect(
        &PackageSource::Local {
            path: p.into(),
            subdirectory: None,
        },
        false,
    )
    .await
    .unwrap();
    assert!(package.servers[0].blocked_reason.is_none());
    assert_eq!(package.servers[0].headers["X-Page-Token"], "page-2");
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
        Err(IntakeError::LimitExceeded { kind: PackageLimitKind::FileBytes, actual, limit })
            if actual == (FILE + 1) as u64 && limit == FILE as u64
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
                reference: None,
                subdirectory: None,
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
        subdirectory: None,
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
    assert!(parse_registry(bad).unwrap().is_empty());
}

#[tokio::test]
#[ignore = "Explicit public GitHub read of the publisher's pinned v1.0 example; no install or probe"]
async fn github_publisher_v1_really_reads_exact_pinned_package() {
    let sha = "8ecba107a5f2b2727d4a9c5c9ba53cc846d8d2bf";
    let source = PackageSource::Github {
        repository: "https://github.com/agentplugins/agent-plugins-example".into(),
        reference: Some(sha.into()),
        subdirectory: None,
    };
    let package = inspect(&source, true).await.unwrap();
    assert_eq!(package.id, "agent-plugins-example");
    assert!(!package.skills.is_empty());
    assert_eq!(
        package.origin,
        PackageOrigin::Github {
            repository: "https://github.com/agentplugins/agent-plugins-example".into(),
            commit: sha.into(),
            reference: Some(sha.into()),
            subdirectory: None,
        }
    );
    assert!(valid_digest(&package.digest));
}

#[tokio::test]
async fn managed_stdio_round_trips_without_exposing_arguments_in_metadata() {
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
                trust_read_only_hints: false,
                invalid_config: None,
                denied_tools: None,
                owner: McpOwner::ExternalPlugin(data.id),
                enabled: true,
                url: String::new(),
                description: None,
                enabled_tools: vec!["lookup".into()],
                plugin_headers: None,
                allow_resources: false,
                transport: McpTransport::Stdio(config.clone()),
            },
        )]),
    };
    runtime.validate().unwrap();
    // Malformed rows remain repairable without blocking the rest of the MCP configuration.
    let healthy = runtime.servers["local"].clone();
    runtime.servers.insert("healthy".into(), healthy.clone());
    runtime.servers.get_mut("local").unwrap().allow_resources = true;
    runtime.validate().unwrap();
    assert!(runtime.servers["healthy"] == healthy);
    let report = crate::mcp::McpSession::probe_saved(
        "local",
        &runtime.servers["local"],
        None,
        &crate::TurnCancellation::new(),
    )
    .await;
    assert_eq!(
        report.code,
        Some(crate::mcp::McpError::InvalidConfig.code())
    );
    assert_eq!(report.cleanup, crate::mcp::McpProbeCleanup::NotStarted);
    assert_eq!(report.status, crate::mcp::McpProbeStatus::Unavailable);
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
            Some(
                if matches!(
                    server.id.as_str(),
                    "plain" | "different" | "reserved" | "path"
                ) {
                    BlockedReason::Environment
                } else {
                    BlockedReason::LocalCommand
                }
            ),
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

#[tokio::test]
async fn github_replay_public_and_private_use_same_verified_snapshot_without_leaking_grant() {
    let client = github_client_with(reqwest::Client::builder().no_proxy()).unwrap();
    let manifest =
        serde_json::to_vec(&json!({"$schema": MANIFEST, "name": "sample-plugin"})).unwrap();
    let sha = "a".repeat(40);
    let tree_sha = "b".repeat(40);
    let blob = git_blob_digest(&manifest);
    let commit_json = json!({"sha": sha, "commit": {"tree":{"sha":tree_sha}}}).to_string();
    let tree_json = json!({"sha":tree_sha,"truncated":false,"tree":[
        {"path":"plugin.json","mode":"100644","type":"blob","sha":blob,"size":manifest.len()}
    ]})
    .to_string();
    let mut digests = std::collections::BTreeSet::new();
    for (reference, anon_status) in [
        ("HEAD", StatusCode::OK),
        ("release/one", StatusCode::NOT_FOUND),
        ("v2.0", StatusCode::UNAUTHORIZED),
        (sha.as_str(), StatusCode::OK),
    ] {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let private = anon_status != StatusCode::OK;
        let grants = AtomicUsize::new(0);
        let calls = AtomicUsize::new(0);
        let repo = github_parts("lab", "example").unwrap();
        let send = |req: Request| {
            let call = calls.fetch_add(1, SeqCst);
            let authorization = req.headers().get(reqwest::header::AUTHORIZATION);
            let mut status = StatusCode::OK;
            let body = if call == 0 || (private && call == 1) {
                assert_eq!(req.url(), &repo.api(&["commits", reference]));
                if call == 0 {
                    status = anon_status;
                }
                commit_json.as_bytes().to_vec()
            } else if call == usize::from(private) + 1 {
                assert_eq!(
                    req.url().path(),
                    format!("/repos/lab/example/git/trees/{tree_sha}")
                );
                tree_json.as_bytes().to_vec()
            } else {
                if private {
                    assert_eq!(
                        req.url().path(),
                        format!("/repos/lab/example/git/blobs/{blob}")
                    );
                    assert_eq!(
                        req.headers().get(reqwest::header::ACCEPT).unwrap(),
                        GITHUB_RAW
                    );
                } else {
                    assert_eq!(req.url().host_str(), Some("raw.githubusercontent.com"));
                    assert!(req.url().path().ends_with(&format!("{sha}/plugin.json")));
                }
                manifest.clone()
            };
            if private && call > 0 {
                assert_eq!(req.url().host_str(), Some("api.github.com"));
                let header = authorization.unwrap();
                assert!(header.is_sensitive());
                assert_eq!(header, "Bearer synthetic-device-fixture");
            } else {
                assert!(authorization.is_none());
            }
            std::future::ready(Ok(Response::from(
                http::Response::builder().status(status).body(body).unwrap(),
            )))
        };
        let package = github_package_with(
            &client,
            github_parts("lab", "example").unwrap(),
            reference,
            None,
            &|| true,
            || {
                grants.fetch_add(1, SeqCst);
                std::future::ready(Some(
                    OAuthAccess::new("synthetic-device-fixture", 0).unwrap(),
                ))
            },
            &send,
        )
        .await
        .unwrap();
        assert_eq!(grants.load(SeqCst), usize::from(private));
        assert_eq!(calls.load(SeqCst), if private { 4 } else { 3 });
        assert_eq!(
            package.origin,
            PackageOrigin::Github {
                repository: "https://github.com/lab/example".into(),
                commit: sha.clone(),
                reference: (reference != "HEAD").then(|| reference.into()),
                subdirectory: None,
            }
        );
        assert_eq!(package.files["plugin.json"], manifest);
        assert!(
            !serde_json::to_string(&package.origin)
                .unwrap()
                .contains("synthetic-device-fixture")
        );
        digests.insert(package.digest);
    }
    assert_eq!(digests.len(), 1);
}

#[tokio::test]
async fn github_replay_login_access_failures_and_unhandled_statuses_preserve_grant_boundary() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let client = github_client_with(reqwest::Client::builder().no_proxy()).unwrap();
    for (grant, retry_status, error, expected_calls) in [
        (false, StatusCode::OK, IntakeError::GithubLoginRequired, 1),
        (
            true,
            StatusCode::UNAUTHORIZED,
            IntakeError::GithubLoginRequired,
            2,
        ),
        (
            true,
            StatusCode::NOT_FOUND,
            IntakeError::GithubAccessDenied,
            2,
        ),
        // The fake sender returns an unhandled response; it does not exercise
        // the production transport's bounded HTTPS redirect handling.
        (
            true,
            StatusCode::FOUND,
            IntakeError::HttpStatus { status: 302 },
            2,
        ),
    ] {
        let calls = AtomicUsize::new(0);
        let send = |req: Request| {
            let n = calls.fetch_add(1, SeqCst);
            assert_eq!(req.url().host_str(), Some("api.github.com"));
            assert_eq!(
                req.headers().contains_key(reqwest::header::AUTHORIZATION),
                n != 0
            );
            let status = if n == 0 {
                StatusCode::NOT_FOUND
            } else {
                retry_status
            };
            let response = http::Response::builder()
                .status(status)
                .header(http::header::LOCATION, "https://untrusted.example/private")
                .body("sensitive response never projected")
                .unwrap();
            std::future::ready(Ok(Response::from(response)))
        };
        let repo = github_parts("lab", "missing").unwrap();
        let result = github_commit(
            &client,
            &repo,
            "HEAD",
            &|| true,
            || {
                std::future::ready(
                    grant.then(|| OAuthAccess::new("synthetic-device-fixture", 0).unwrap()),
                )
            },
            &send,
        )
        .await;
        assert_eq!(result.err(), Some(error));
        assert_eq!(calls.load(SeqCst), expected_calls);
    }
    for url in [
        "https://raw.githubusercontent.com/lab/p/pkg",
        "https://api.github.com.untrusted.example/path",
        "https://api.github.com:444/path",
        "http://api.github.com/path",
        "https://token@api.github.com/path",
    ] {
        assert_eq!(
            ensure_github_api(&Url::parse(url).unwrap()),
            Err(IntakeError::InvalidSource)
        );
    }
}

#[tokio::test]
async fn github_passive_head_only_reads_sha_of_tracked_ref_and_never_downloads() {
    let client = github_client_with(reqwest::Client::builder().no_proxy()).unwrap();
    let repo = github_parts("lab", "example").unwrap();
    let sha = "a".repeat(40);
    for reference in ["HEAD", "release/one", "v2"] {
        let count = std::sync::atomic::AtomicUsize::new(0);
        let send = |req: Request| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(req.url(), &repo.api(&["commits", reference]));
            assert_eq!(req.method(), http::Method::GET);
            assert_eq!(
                req.headers().get(reqwest::header::ACCEPT).unwrap(),
                GITHUB_SHA
            );
            assert!(!req.headers().contains_key(reqwest::header::AUTHORIZATION));
            std::future::ready(Ok(Response::from(http::Response::new(sha.clone()))))
        };
        let actual = github_head_with(
            &client,
            &repo,
            reference,
            &|| true,
            || async {
                panic!("public reads must not load a protected grant");
            },
            &send,
        )
        .await
        .unwrap();
        assert_eq!(actual, sha);
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
    assert_eq!(
        github_head(
            &repo.canonical(),
            Some(&sha),
            || true,
            || async {
                panic!("pinned references never use the network");
            }
        )
        .await
        .unwrap(),
        sha
    );
}

#[test]
fn managed_script_intake_is_inert_and_digest_bound() {
    let root = fixture();
    let p = root.path();
    let launch = json!({"fixture":{"type":"stdio","command":"node",
        "args":["${CLEW_PLUGIN_ROOT}/nested/server.js"],"cwd":"${CLAUDE_PLUGIN_ROOT}/nested"}});
    mcp(p, launch);
    write(
        p,
        "nested/server.js",
        "throw new Error('never executed in intake');",
    );
    write(
        p,
        "nested/package.json",
        r#"{"scripts":{"install":"false"}}"#,
    );
    write(p, "nested/unused.py", "# sibling module candidate");
    let first = parse_package(origin(p), read_local_files(p).unwrap(), false).unwrap();
    assert!(first.servers[0].stdio.is_some());
    assert!(first.files.contains_key("nested/server.js"));
    assert!(first.files.contains_key("nested/unused.py"));
    assert!(first.files.contains_key("nested/package.json"));
    write(p, "nested/server.js", "// changed bytes");
    let second = parse_package(origin(p), read_local_files(p).unwrap(), false).unwrap();
    assert_ne!(first.digest, second.digest);
    mcp(
        p,
        json!({"fixture":{"type":"stdio","command":"node",
        "args":["${CLEW_PLUGIN_ROOT}/nested/../else.js"]}}),
    );
    assert!(matches!(read_local_files(p), Err(IntakeError::UnsafePath)));
}

#[tokio::test]
async fn claude_metadata_aliases_unknown_fields_and_explicit_null_are_forward_compatible() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), ".claude-plugin/plugin.json", br#"{
        "name":"future-plugin","version":null,"description":null,"author":{"name":null,"future":true},
        "$schema":"https://example.org/future/plugin.schema.json","future":{"setting":true}
    }"#);
    write(
        dir.path(),
        ".mcp.json",
        br#"{"mcpServers":{
        "web":{"type":"http","url":"https://example.org/mcp","headers":null,"future":true},
        "local":{"command":"npx","args":["-y","example-server"],"env":null,"cwd":null},
        "inferred":{"url":"https://example.org/inferred"},
        "broken":{"type":"http","url":32}
    },"future":true}"#,
    );
    let package = inspect(
        &PackageSource::Local {
            path: dir.path().into(),
            subdirectory: None,
        },
        false,
    )
    .await
    .unwrap();
    assert_eq!(package.id, "future-plugin");
    assert_eq!(package.servers.len(), 4);
    let inferred = package.servers.iter().find(|s| s.id == "inferred").unwrap();
    assert_eq!(inferred.transport, DeclaredTransport::StreamableHttp);
    assert!(inferred.blocked_reason.is_none());
    assert_eq!(
        inferred.endpoint.as_deref(),
        Some("https://example.org/inferred")
    );
    assert!(
        package
            .servers
            .iter()
            .find(|s| s.id == "web")
            .unwrap()
            .blocked_reason
            .is_none()
    );
    assert!(
        package
            .servers
            .iter()
            .find(|s| s.id == "local")
            .unwrap()
            .stdio
            .is_some()
    );
    assert_eq!(
        package
            .servers
            .iter()
            .find(|s| s.id == "broken")
            .unwrap()
            .blocked_reason,
        Some(BlockedReason::InvalidDeclaration)
    );
    assert!(package.files.contains_key("plugin.json"));
    assert!(!package.files.contains_key(".claude-plugin/plugin.json"));
    let saved = tempfile::tempdir().unwrap();
    for (path, bytes) in &package.files {
        write(saved.path(), path, bytes);
    }
    assert_eq!(
        read_installed(saved.path(), package.origin).unwrap().digest,
        package.digest
    );
}

#[test]
fn registry_bad_row_does_not_hide_healthy_entries_or_allow_duplicate_keys() {
    let input=br#"{"version":1,"future":true,"plugins":[
        {"id":"bad","repository":7},
        {"id":"good","repository":"https://github.com/acme/plugin.git/","description":null,"future":1},
        {"id":"bad-url","repository":"https://example.org/plugin"}
    ]}"#;
    let entries = parse_registry(input).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].repository, "https://github.com/acme/plugin");
    assert!(parse_registry(br#"{"version":1,"version":2,"plugins":[]}"#).is_err());
}

#[test]
fn github_tree_accepts_claude_metadata_parent_without_admitting_other_dot_trees() {
    let entry = |path: &str, kind: &str, mode: &str| GitEntry {
        path: path.into(),
        kind: kind.into(),
        mode: mode.into(),
        sha: "a".repeat(40),
        size: (kind == "blob").then_some(32),
    };
    let tree = GitTree {
        sha: "a".repeat(40),
        truncated: false,
        tree: vec![
            entry(".claude-plugin", "tree", "040000"),
            entry(".claude-plugin/plugin.json", "blob", "100644"),
            entry(".mcp.json", "blob", "100644"),
            entry(".git", "tree", "040000"),
            entry(".git/config", "blob", "100644"),
        ],
    };
    let files = selected_git_entries(tree).unwrap();
    assert_eq!(
        files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        [".claude-plugin/plugin.json", ".mcp.json"]
    );
}

#[test]
fn registry_diagnostics_identify_each_bad_row_without_echoing_untrusted_values() {
    let report = parse_registry_report(
        br#"{"version":1,"plugins":[
        {"id":"healthy","repository":"https://github.com/acme/plugin"},
        {"id":"bad","repository":"https://example.org/?secret=NEVER_PRINT"},
        {"id":"bad-type","repository":42},
        {"id":"healthy","repository":"https://github.com/acme/other"}
    ]}"#,
    )
    .unwrap();
    assert_eq!(report.entries.len(), 1);
    assert_eq!(report.diagnostics.len(), 3);
    assert!(report.diagnostics[0].starts_with("Entry 2:"));
    assert!(report.diagnostics[2].contains("duplicate"));
    assert!(!report.diagnostics.join(" ").contains("NEVER_PRINT"));
}
