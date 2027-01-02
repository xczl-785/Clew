use super::*;
use std::fs;

fn web_window_covers_reported_match(
    text: &str,
    pattern: &str,
    window_offset: u64,
    match_offsets: &[u64],
) -> bool {
    !pattern.is_empty()
        && match_offsets.iter().any(|offset| {
            let Some(relative) = offset
                .checked_sub(window_offset)
                .and_then(|relative| usize::try_from(relative).ok())
            else {
                return false;
            };
            text.char_indices()
                .nth(relative)
                .is_some_and(|(byte, _)| text[byte..].starts_with(pattern))
        })
}

#[test]
fn web_continuation_can_read_the_second_reported_match() {
    assert!(web_window_covers_reported_match(
        "甲needle尾",
        "needle",
        99,
        &[10, 100]
    ));
    assert!(!web_window_covers_reported_match(
        "甲needle尾",
        "needle",
        99,
        &[10, 101]
    ));
    assert!(!web_window_covers_reported_match(
        "甲needle尾",
        "needle",
        99,
        &[10]
    ));
}

#[test]
fn web_tools_are_injected_for_parent_child_and_reopened_sessions() {
    use clew::ToolExecutor;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};

    fn assert_web(tools: &ToolRegistry) {
        let specs = tools.specifications();
        for name in ["web_search", "web_open", "web_find"] {
            assert!(specs.iter().any(|spec| spec.name() == name), "{name}");
        }
    }

    let fixture = Fixture::new();
    let library_tools = ToolRegistry::new(fixture.factory.repository.clone());
    assert!(
        !library_tools
            .specifications()
            .iter()
            .any(|spec| spec.name().starts_with("web_"))
    );
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("web-parent").unwrap();
    let path = store.path().to_owned();
    let parent = fixture.factory.assemble(store, &snapshot).unwrap();
    let permissions = parent.permissions.clone();
    let (_, tools, _) = parent.agent.into_parts();
    assert_web(&tools);

    let origin =
        SubagentOrigin::from_history("web-parent", "web-child", ForkHistory::None, &[]).unwrap();
    let child = fixture
        .factory
        .clone()
        .with_parent_permissions(permissions)
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("web-child", "first").unwrap(),
            &snapshot,
            origin,
        )
        .unwrap();
    let (_, tools, _) = child.agent.into_parts();
    assert_web(&tools);

    let reopened = fixture.factory.open(&path, &snapshot).unwrap();
    let (_, tools, _) = reopened.agent.into_parts();
    assert_web(&tools);
}

#[tokio::test]
#[ignore = "Explicit live web check: requires CLEW_WEB_LIVE_CONFIG, CLEW_WEB_LIVE_URL and CLEW_WEB_LIVE_PATTERN; uses existing model credentials and public search/fetch"]
async fn live_web_search_open_find_and_citation() {
    use clew::{HistoryEntry, ModelRequestTiming};
    use std::time::Duration;

    struct FailureSummary(Vec<serde_json::Value>);
    impl Drop for FailureSummary {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!(
                    "live web tool summary: {}",
                    serde_json::Value::Array(self.0.clone())
                );
            }
        }
    }

    let path = std::env::var_os("CLEW_WEB_LIVE_CONFIG")
        .map(PathBuf::from)
        .expect("set CLEW_WEB_LIVE_CONFIG to the chosen existing configuration");
    let config =
        AppConfig::load(&path).unwrap_or_else(|_| panic!("live configuration could not be loaded"));
    let profile = std::env::var("CLEW_WEB_LIVE_PROFILE").ok();
    let model = config
        .resolve_model(profile.as_deref())
        .unwrap_or_else(|_| panic!("live profile could not be resolved"))
        .with_accounts_root(crate::siwc_management::accounts_root(&path));
    let snapshot = ModelSnapshot::prepare(model)
        .unwrap_or_else(|_| panic!("live model credentials or settings unavailable"));
    let url =
        std::env::var("CLEW_WEB_LIVE_URL").expect("set CLEW_WEB_LIVE_URL to a public document");
    let pattern = std::env::var("CLEW_WEB_LIVE_PATTERN")
        .expect("set CLEW_WEB_LIVE_PATTERN to a known phrase near the document tail");
    let fixture = Fixture::new();
    let permissions = config
        .permissions()
        .resolve(fixture.factory.repository.root(), &[])
        .unwrap();
    assert_eq!(
        permissions.network(),
        clew::permissions::NetworkPermission::Allow,
        "live test requires an explicitly network-enabled configuration"
    );
    let store = fixture.catalog.create("live-web").unwrap();
    let identity =
        SessionIdentity::new(store.thread_id(), crate::new_runtime_id("live-web-session")).unwrap();
    let tools = ToolRegistry::new(fixture.factory.repository.clone())
        .with_permissions(permissions)
        .unwrap()
        .with_web_retrieval(
            identity.session_id().as_str(),
            std::sync::Arc::new(clew::web::ParallelClient::new()),
        );
    let mut agent = Agent::with_tool_executor(
        ProductionModel::new(snapshot.config),
        tools,
        clew::AgentLimits::new(2, crate::REQUEST_SIZE_SAFETY_LIMIT_BYTES).unwrap(),
        identity,
    )
    .with_tool_execution_runtime(ToolExecutionRuntime::new(2))
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(10), Duration::from_secs(90)).unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let prompt = format!(
        "This is a public web tool validation. Use only web_search, web_open and web_find. First web_search for the official documentation at {url}. Then web_open that exact URL. Next web_find its returned doc_ref for the literal phrase {pattern:?}, which is near the document tail. Then web_open the same doc_ref at a returned match offset to read the matching passage. Finally briefly report the passage you actually read and cite the source as a Markdown URL link. Do not use repository or command tools."
    );
    let answer = tokio::time::timeout(Duration::from_secs(240), agent.run_turn(&prompt))
        .await
        .expect("live web validation exceeded its total budget")
        .unwrap_or_else(|_| panic!("live model/web tool loop failed; inspect safe diagnostics"));
    let (_, _, history) = agent.into_parts();
    let calls: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallBatch(batch) => Some(batch.calls()),
            _ => None,
        })
        .flatten()
        .collect();
    let _failure_summary = FailureSummary(
        calls
            .iter()
            .map(|call| {
                let arguments: serde_json::Value =
                    serde_json::from_str(call.arguments()).unwrap_or_default();
                let output = history
                    .entries()
                    .iter()
                    .find_map(|entry| match entry {
                        HistoryEntry::FunctionCallOutput(output)
                            if output.call_id() == call.id() =>
                        {
                            serde_json::from_str::<serde_json::Value>(output.content()).ok()
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                let offsets: Vec<_> = output["matches"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item["offset"].as_u64())
                    .collect();
                serde_json::json!({
                    "tool": call.tool_name(),
                    "doc_ref": output.get("doc_ref").or_else(|| arguments.get("doc_ref")),
                    "offset": output.get("offset"), "next_offset": output.get("next_offset"),
                    "text_chars": output["text"].as_str().map(|text| text.chars().count()),
                    "match_offsets": offsets,
                })
            })
            .collect(),
    );
    assert!(
        answer.content().contains("]("),
        "final answer must cite a URL"
    );
    assert!(
        answer.content().contains(&url),
        "final citation must identify the requested source"
    );
    assert!(
        calls
            .iter()
            .all(|call| matches!(call.tool_name(), "web_search" | "web_open" | "web_find")),
        "the live scenario must only execute web tools"
    );
    let successful_names: Vec<_> = calls.iter().filter(|call| history.entries().iter().any(|entry| {
        matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.call_id() == call.id() && !output.is_error())
    })).map(|call| call.tool_name()).collect();
    let search = successful_names
        .iter()
        .position(|name| *name == "web_search")
        .expect("successful search");
    let first_open = successful_names
        .iter()
        .enumerate()
        .skip(search + 1)
        .find(|(_, name)| **name == "web_open")
        .map(|(index, _)| index)
        .expect("successful URL open after search");
    let find = successful_names
        .iter()
        .enumerate()
        .skip(first_open + 1)
        .find(|(_, name)| **name == "web_find")
        .map(|(index, _)| index)
        .expect("successful find after open");
    assert!(
        successful_names
            .iter()
            .skip(find + 1)
            .any(|name| *name == "web_open"),
        "successful continuation after find"
    );
    let successful: Vec<_> = calls
        .iter()
        .filter_map(|call| {
            let output = history.entries().iter().find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output)
                    if output.call_id() == call.id() && !output.is_error() =>
                {
                    Some(output)
                }
                _ => None,
            })?;
            let arguments: serde_json::Value = serde_json::from_str(call.arguments()).ok()?;
            let output: serde_json::Value = serde_json::from_str(output.content()).ok()?;
            Some((call.tool_name(), arguments, output))
        })
        .collect();
    let opened_ref = successful
        .iter()
        .find_map(|(name, arguments, output)| {
            (*name == "web_open" && arguments["url"].as_str() == Some(url.as_str()))
                .then(|| output["doc_ref"].as_str())
                .flatten()
        })
        .expect("the requested URL must produce an acquired document");
    let match_offsets: Vec<_> = successful
        .iter()
        .filter(|(name, arguments, _)| {
            *name == "web_find"
                && arguments["doc_ref"].as_str() == Some(opened_ref)
                && arguments["pattern"].as_str() == Some(pattern.as_str())
        })
        .flat_map(|(_, _, output)| output["matches"].as_array().into_iter().flatten())
        .filter_map(|item| item["offset"].as_u64())
        .collect();
    assert!(
        !match_offsets.is_empty(),
        "the requested tail phrase must actually be found in that document"
    );
    assert!(
        successful.iter().any(|(name, arguments, output)| {
            *name == "web_open"
                && arguments["doc_ref"].as_str() == Some(opened_ref)
                && output["offset"]
                    .as_u64()
                    .zip(output["text"].as_str())
                    .is_some_and(|(offset, text)| {
                        web_window_covers_reported_match(text, &pattern, offset, &match_offsets)
                    })
        }),
        "the acquired document must be continued to a window containing the tail phrase"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_commands_are_injected_for_parent_child_and_reopened_sessions() {
    use clew::ToolExecutor;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};

    fn assert_commands(tools: &clew::ToolRegistry) {
        let specs = tools.specifications();
        for name in ["run_command", "poll_command", "stop_command"] {
            assert!(specs.iter().any(|spec| spec.name() == name), "{name}");
        }
        let run = specs
            .iter()
            .find(|spec| spec.name() == "run_command")
            .unwrap();
        assert!(run.description().contains("/bin/sh command on macOS"));
        assert!(run.description().contains("sandbox mode"));
        assert!(
            run.description()
                .contains("No automatic retry or implicit unsandboxed fallback")
        );
        assert!(!run.description().contains("PowerShell"));
    }

    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("mac-parent").unwrap();
    let path = store.path().to_owned();
    let parent = fixture.factory.assemble(store, &snapshot).unwrap();
    let permissions = parent.permissions.clone();
    let (_, tools, _) = parent.agent.into_parts();
    assert_commands(&tools);

    let origin =
        SubagentOrigin::from_history("mac-parent", "mac-child", ForkHistory::None, &[]).unwrap();
    let child = fixture
        .factory
        .clone()
        .with_parent_permissions(permissions)
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("mac-child", "first").unwrap(),
            &snapshot,
            origin,
        )
        .unwrap();
    let (_, tools, _) = child.agent.into_parts();
    assert_commands(&tools);

    let reopened = fixture.factory.open(&path, &snapshot).unwrap();
    let (_, tools, _) = reopened.agent.into_parts();
    assert_commands(&tools);
}

#[test]
fn instruction_sources_apply_to_parent_child_and_reopened_sessions() {
    use clew::ToolExecutor;
    use clew::project_instructions::{GlobalInstructionSource, InstructionScope};
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let application = fixture
        .factory
        .repository
        .root()
        .parent()
        .unwrap()
        .join("application-rules");
    fs::create_dir_all(&application).unwrap();
    fs::write(application.join("AGENTS.md"), "GLOBAL_V1").unwrap();
    let rules = fixture.factory.repository.root().join("AGENTS.md");
    fs::write(&rules, "PROJECT_V1").unwrap();
    let factory = fixture
        .factory
        .clone()
        .with_global_instruction_source(GlobalInstructionSource::Directory(application.clone()));
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("global-parent").unwrap();
    let path = store.path().to_owned();
    let parent = factory.assemble(store, &snapshot).unwrap();
    let permissions = parent.permissions.clone();
    let (_, tools, _) = parent.agent.into_parts();
    let documents = &tools.project_instructions().unwrap().documents;
    assert_eq!(documents[0].scope, InstructionScope::Global);
    assert_eq!(documents[0].content, "GLOBAL_V1");
    assert_eq!(documents[1].content, "PROJECT_V1");
    let child_factory = factory
        .clone()
        .with_parent_permissions(permissions)
        .with_global_instruction_source(GlobalInstructionSource::Inherited(
            tools.project_instructions().unwrap().global_documents(),
        ));
    fs::write(application.join("AGENTS.md"), "GLOBAL_V2").unwrap();
    fs::write(&rules, "PROJECT_V2").unwrap();
    let origin =
        SubagentOrigin::from_history("global-parent", "global-child", ForkHistory::None, &[])
            .unwrap();
    let child = child_factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("global-child", "first").unwrap(),
            &snapshot,
            origin,
        )
        .unwrap();
    let (_, tools, _) = child.agent.into_parts();
    assert_eq!(
        tools.project_instructions().unwrap().documents[0].content,
        "GLOBAL_V1"
    );
    assert_eq!(
        tools.project_instructions().unwrap().documents[1].content,
        "PROJECT_V2"
    );
    let reopened = factory.open(&path, &snapshot).unwrap();
    let (_, tools, _) = reopened.agent.into_parts();
    assert_eq!(
        tools.project_instructions().unwrap().documents[0].content,
        "GLOBAL_V2"
    );
    assert_eq!(
        tools.project_instructions().unwrap().documents[1].content,
        "PROJECT_V2"
    );
}

#[test]
fn instruction_discovery_is_applied_and_inherited_independently_of_global_text() {
    use clew::ToolExecutor;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let mut factory = fixture.factory.clone();
    factory.startup_settings = AppConfig::parse(
        r#"{"project_instructions":{"root_markers":[],"fallback_filenames":["TEAM.md"]}}"#,
    )
    .unwrap();
    fs::write(factory.repository.root().join("TEAM.md"), "TEAM_RULE").unwrap();
    fs::write(factory.repository.root().join("OTHER.md"), "OTHER_RULE").unwrap();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("discovery-parent").unwrap();
    let path = store.path().to_path_buf();
    let parent = factory.assemble(store, &snapshot).unwrap();
    let child_factory = factory
        .clone()
        .with_parent_permissions(parent.permissions.clone())
        .with_parent_instruction_discovery(parent.instruction_discovery.clone());
    let (_, tools, _) = parent.agent.into_parts();
    assert_eq!(
        tools.project_instructions().unwrap().documents[0].content,
        "TEAM_RULE"
    );
    assert!(
        tools
            .project_instructions()
            .unwrap()
            .render()
            .contains("TEAM.md")
    );
    let mut child_factory = child_factory;
    child_factory.startup_settings = AppConfig::parse(
        r#"{"project_instructions":{"root_markers":[],"fallback_filenames":["OTHER.md"]}}"#,
    )
    .unwrap();
    let origin = SubagentOrigin::from_history(
        "discovery-parent",
        "discovery-child",
        ForkHistory::None,
        &[],
    )
    .unwrap();
    let child = child_factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("discovery-child", "first").unwrap(),
            &snapshot,
            origin,
        )
        .unwrap();
    let (_, tools, _) = child.agent.into_parts();
    assert_eq!(
        tools.project_instructions().unwrap().documents[0].content,
        "TEAM_RULE"
    );
    factory.startup_settings = child_factory.startup_settings;
    let reopened = factory.open(&path, &snapshot).unwrap();
    let (_, tools, _) = reopened.agent.into_parts();
    assert_eq!(
        tools.project_instructions().unwrap().documents[0].content,
        "OTHER_RULE"
    );
}

#[test]
fn instruction_sources_truncation_has_a_localized_visible_notice() {
    let fixture = Fixture::new();
    fs::write(
        fixture.factory.repository.root().join("AGENTS.md"),
        "x".repeat(32 * 1024 + 1),
    )
    .unwrap();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("truncated-rules").unwrap();
    let prepared = fixture.factory.assemble(store, &snapshot).unwrap();
    let notice = prepared
        .instruction_notice
        .expect("truncation must be visible");
    for language in ["en", "zh-Hans", "zh-Hant"] {
        let locale = clew::i18n::LocaleSnapshot::new(language).unwrap();
        let text = locale.text(&notice);
        assert!(text.contains("AGENTS.md"), "{text}");
        assert!(text.contains("32"), "{text}");
    }
}

#[test]
fn project_rules_are_loaded_for_new_reopened_and_child_sessions() {
    use clew::ToolExecutor;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let rules = fixture.factory.repository.root().join("AGENTS.md");
    fs::write(&rules, "RULES_V1").unwrap();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("rules-parent").unwrap();
    let path = store.path().to_path_buf();
    let parent = fixture.factory.assemble(store, &snapshot).unwrap();
    let (_, parent_tools, _) = parent.agent.into_parts();
    assert_eq!(
        parent_tools.project_instructions().unwrap().documents[0].content,
        "RULES_V1"
    );

    fs::write(&rules, "RULES_V2").unwrap();
    assert_eq!(
        parent_tools.project_instructions().unwrap().documents[0].content,
        "RULES_V1"
    );
    let reopened = fixture.factory.open(&path, &snapshot).unwrap();
    let (_, reopened_tools, _) = reopened.agent.into_parts();
    assert_eq!(
        reopened_tools.project_instructions().unwrap().documents[0].content,
        "RULES_V2"
    );

    let origin =
        SubagentOrigin::from_history("rules-parent", "rules-child", ForkHistory::None, &[])
            .unwrap();
    let child = fixture
        .factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("rules-child", "first-child-session").unwrap(),
            &snapshot,
            origin,
        )
        .unwrap();
    let (_, child_tools, _) = child.agent.into_parts();
    assert_eq!(
        child_tools.project_instructions().unwrap().documents[0].content,
        "RULES_V2"
    );

    fs::write(&rules, "RULES_V3").unwrap();
    let child = fixture
        .factory
        .reopen_subagent(
            &fixture.catalog,
            "rules-parent",
            SessionIdentity::new("rules-child", "reopened-child-session").unwrap(),
            &snapshot,
        )
        .unwrap();
    let (_, child_tools, _) = child.agent.into_parts();
    assert_eq!(
        child_tools.project_instructions().unwrap().documents[0].content,
        "RULES_V3"
    );
}

#[test]
fn invalid_project_rules_do_not_block_session_and_can_recover() {
    let fixture = Fixture::new();
    fs::write(
        fixture.factory.repository.root().join("AGENTS.md"),
        [b'x', 0],
    )
    .unwrap();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("invalid-rules").unwrap();
    let prepared = fixture.factory.assemble(store, &snapshot).unwrap();
    let notice = prepared.instruction_notice.as_ref().unwrap();
    for language in ["en", "zh-Hans", "zh-Hant"] {
        let message = clew::i18n::LocaleSnapshot::new(language)
            .unwrap()
            .text(notice);
        assert!(message.contains("AGENTS.md"), "{message}");
        assert!(message.contains("BinaryFile"), "{message}");
    }
    let (_, mut tools, _) = prepared.agent.into_parts();
    assert!(tools.project_instructions().is_none());
    fs::write(
        fixture.factory.repository.root().join("AGENTS.md"),
        "Recovered rules",
    )
    .unwrap();
    tools.refresh_project_instructions().unwrap();
    assert_eq!(
        tools.project_instructions().unwrap().documents[0].content,
        "Recovered rules"
    );
    fs::write(fixture.factory.repository.root().join("AGENTS.md"), [0]).unwrap();
    assert!(tools.refresh_project_instructions().is_err());
    assert!(
        tools.project_instructions().is_none(),
        "never replay stale rules"
    );
}

#[test]
fn session_permissions_reload_for_new_session_but_children_inherit_parent() {
    let fixture = Fixture::new();
    let app = fixture.root.join("app");
    fs::create_dir_all(&app).unwrap();
    let config_path = app.join("config.json");
    fs::write(&config_path, r#"{"permissions":{"include_temp":false}}"#).unwrap();
    let factory = fixture
        .factory
        .clone()
        .with_skill_environment(SkillEnvironment {
            application: clew::local_data_root::LocalDataRoot::new(&app),
            home: fixture.root.join("home"),
            discovery_directory: fixture.factory.repository.root().to_path_buf(),
            config_path: config_path.clone(),
        });
    let history = app.join("threads/parent.jsonl");
    let parent = factory.session_permissions(&history).unwrap();
    let child_factory = factory
        .clone()
        .with_parent_permissions(Some(parent.clone()));
    fs::write(
        &config_path,
        r#"{"permissions":{"include_temp":false,"network":"allow"}}"#,
    )
    .unwrap();
    assert_eq!(parent.network(), clew::permissions::NetworkPermission::Deny);
    assert_eq!(child_factory.session_permissions(&history).unwrap(), parent);
    assert_eq!(
        factory.session_permissions(&history).unwrap().network(),
        clew::permissions::NetworkPermission::Allow
    );
    assert!(
        parent
            .readonly()
            .iter()
            .any(|path| path == &fs::canonicalize(&app).unwrap())
    );
    assert!(
        parent
            .readonly()
            .iter()
            .any(|path| path.ends_with("config.json.bak"))
    );
    fs::remove_file(&config_path).unwrap();
    assert_eq!(
        factory.session_permissions(&history).unwrap().network(),
        clew::permissions::NetworkPermission::Deny
    );
    fs::write(&config_path, "malformed").unwrap();
    assert!(factory.session_permissions(&history).is_err());
    assert_eq!(child_factory.session_permissions(&history).unwrap(), parent);
}

#[test]
fn child_approval_group_observes_parent_mode_without_inheriting_action_grants() {
    use clew::approvals::ApprovalMode;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let parent = fixture
        .factory
        .assemble(
            fixture.catalog.create("approval-parent").unwrap(),
            &snapshot,
        )
        .unwrap();
    let broker = parent.agent.approval_broker().unwrap();
    let child_factory = fixture
        .factory
        .clone()
        .with_parent_permissions(parent.permissions.clone())
        .with_parent_approval_broker(Some(broker.clone()));
    let origin =
        SubagentOrigin::from_history("approval-parent", "approval-child", ForkHistory::None, &[])
            .unwrap();
    let child = child_factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("approval-child", "child-session").unwrap(),
            &snapshot,
            origin,
        )
        .unwrap();
    assert!(
        !child
            .agent
            .effective_permissions_snapshot()
            .unwrap()
            .is_unrestricted()
    );
    broker.set_mode(ApprovalMode::FullAccess).unwrap();
    assert!(
        parent
            .agent
            .effective_permissions_snapshot()
            .unwrap()
            .is_unrestricted()
    );
    assert!(
        child
            .agent
            .effective_permissions_snapshot()
            .unwrap()
            .is_unrestricted()
    );
    broker.set_mode(ApprovalMode::Ask).unwrap();
    assert!(
        !child
            .agent
            .effective_permissions_snapshot()
            .unwrap()
            .is_unrestricted()
    );
    assert!(broker.pending().is_empty());
    assert_ne!(
        parent.agent.approval_session().unwrap().session_id(),
        child.agent.approval_session().unwrap().session_id()
    );
}

#[test]
fn blank_initial_permission_choice_applies_to_created_session_without_replacing_baseline() {
    use clew::approvals::ApprovalMode;
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let factory = fixture
        .factory
        .clone()
        .with_initial_approval_mode(Some(ApprovalMode::FullAccess));
    let prepared = factory
        .assemble(fixture.catalog.create("blank-selected").unwrap(), &snapshot)
        .unwrap();
    assert_eq!(
        prepared.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::FullAccess
    );
    assert!(
        prepared
            .agent
            .effective_permissions_snapshot()
            .unwrap()
            .is_unrestricted()
    );
    assert!(!prepared.permissions.unwrap().is_unrestricted());
    assert_eq!(
        fixture.factory.startup_settings.permissions().mode,
        ApprovalMode::Ask
    );
}

#[test]
fn thread_permission_mode_survives_reopen_and_global_default_changes() {
    use clew::approvals::ApprovalMode;
    let fixture = Fixture::new();
    let config_path = fixture.root.join("permission-config.json");
    fs::write(&config_path, r#"{"permissions":{"mode":"full_access"}}"#).unwrap();
    let factory = fixture
        .factory
        .clone()
        .with_skill_environment(SkillEnvironment {
            application: clew::local_data_root::LocalDataRoot::new(fixture.root.join("app")),
            home: fixture.root.join("home"),
            discovery_directory: fixture.factory.repository.root().to_path_buf(),
            config_path: config_path.clone(),
        });
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("saved-permission").unwrap();
    let path = store.path().to_owned();
    let prepared = factory.assemble(store, &snapshot).unwrap();
    assert_eq!(
        prepared.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::FullAccess
    );
    drop(prepared);
    fs::write(&config_path, r#"{"permissions":{"mode":"ask"}}"#).unwrap();
    let reopened = factory.open(&path, &snapshot).unwrap();
    assert_eq!(
        reopened.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::FullAccess
    );
    drop(reopened);
    let another = factory
        .assemble(
            fixture.catalog.create("other-permission").unwrap(),
            &snapshot,
        )
        .unwrap();
    assert_eq!(
        another.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::Ask
    );
    assert_eq!(
        fs::read_to_string(&config_path).unwrap(),
        r#"{"permissions":{"mode":"ask"}}"#
    );
}

#[test]
fn changing_thread_permission_persists_without_changing_new_thread_default() {
    use clew::approvals::ApprovalMode;
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("changed-permission").unwrap();
    let path = store.path().to_owned();
    let prepared = fixture.factory.assemble(store, &snapshot).unwrap();
    prepared
        .agent
        .approval_broker()
        .unwrap()
        .set_mode(ApprovalMode::FullAccess)
        .unwrap();
    drop(prepared);
    let reopened = fixture.factory.open(&path, &snapshot).unwrap();
    assert_eq!(
        reopened.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::FullAccess
    );
    drop(reopened);
    let next = fixture
        .factory
        .assemble(
            fixture.catalog.create("unchanged-default").unwrap(),
            &snapshot,
        )
        .unwrap();
    assert_eq!(
        next.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::Ask
    );
}

#[test]
fn initial_permission_override_only_applies_to_new_threads() {
    use clew::approvals::ApprovalMode;
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("saved-ask-before-override").unwrap();
    let path = store.path().to_owned();
    let prepared = fixture.factory.assemble(store, &snapshot).unwrap();
    assert_eq!(
        prepared.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::Ask
    );
    drop(prepared);
    let sidecar_path = path.with_extension("permissions.json");
    let saved_before = fs::read(&sidecar_path).unwrap();

    let temporary = fixture
        .factory
        .clone()
        .with_initial_approval_mode(Some(ApprovalMode::FullAccess));
    let reopened = temporary.open(&path, &snapshot).unwrap();
    assert_eq!(
        reopened.agent.approval_broker().unwrap().mode_snapshot().0,
        ApprovalMode::Ask
    );
    drop(reopened);
    assert_eq!(fs::read(&sidecar_path).unwrap(), saved_before);

    let temporary_thread = temporary
        .assemble(
            fixture.catalog.create("temporary-default-full").unwrap(),
            &snapshot,
        )
        .unwrap();
    assert_eq!(
        temporary_thread
            .agent
            .approval_broker()
            .unwrap()
            .mode_snapshot()
            .0,
        ApprovalMode::FullAccess
    );
    let ordinary_thread = fixture
        .factory
        .assemble(
            fixture.catalog.create("original-default-ask").unwrap(),
            &snapshot,
        )
        .unwrap();
    assert_eq!(
        ordinary_thread
            .agent
            .approval_broker()
            .unwrap()
            .mode_snapshot()
            .0,
        ApprovalMode::Ask
    );
    assert_eq!(fs::read(&sidecar_path).unwrap(), saved_before);
}

#[test]
fn reopening_thread_without_permission_metadata_is_rejected() {
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("old-permission-format").unwrap();
    let path = store.path().to_owned();
    drop(store);
    assert!(fixture.factory.open(&path, &snapshot).is_err());
}

#[test]
fn repository_configuration_cannot_grant_session_permissions() {
    let fixture = Fixture::new();
    let config_path = fixture.factory.repository.root().join("config.json");
    fs::write(&config_path, r#"{"permissions":{"network":"allow"}}"#).unwrap();
    let factory = fixture
        .factory
        .clone()
        .with_skill_environment(SkillEnvironment {
            application: clew::local_data_root::LocalDataRoot::new(fixture.root.join("app")),
            home: fixture.root.join("home"),
            discovery_directory: fixture.factory.repository.root().to_path_buf(),
            config_path,
        });
    assert!(
        factory
            .session_permissions(&fixture.root.join("app/thread.jsonl"))
            .is_err()
    );
}

#[test]
fn system_skills_share_cli_tui_desktop_factory_and_survive_reopen_and_child_creation() {
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    use clew::{
        TurnCancellation,
        skills::{SkillSource, SkillsSession},
    };
    fn verify(session: SkillsSession) {
        let token = TurnCancellation::new();
        let catalog = session.discover(&token).unwrap();
        assert!(catalog.is_complete());
        let entry = catalog
            .entries()
            .iter()
            .find(|e| e.package.name() == "clew-docs")
            .unwrap();
        assert_eq!(entry.source, SkillSource::System);
        let id = entry.package.id().path().to_owned();
        session.install_catalog(catalog);
        let installed = session.read_main(&id, &token).unwrap();
        assert_eq!(
            installed.content,
            include_str!("../../assets/system-skills/clew-docs/SKILL.md")
        );
        assert_eq!(session.resolve_mentions("Use $clew-docs").unwrap().len(), 1);
    }
    let f = Fixture::new();
    let factory = f.factory.clone().with_skill_environment(SkillEnvironment {
        application: clew::local_data_root::LocalDataRoot::new(f.root.join("app")),
        home: f.root.join("clean-home"),
        discovery_directory: f.factory.repository.root().to_owned(),
        config_path: f.root.join("absent-config.json"),
    });
    // This factory is assembled by StartupSession for CLI/TUI and app-server.
    verify(factory.workspace_skills().unwrap().unwrap());
    let snapshot = ModelSnapshot::prepare(f.model.clone()).unwrap();
    let store = f.catalog.create("system-parent").unwrap();
    let path = store.path().to_owned();
    let parent = factory.assemble(store, &snapshot).unwrap();
    verify(parent.agent.skills_session().unwrap());
    let permissions = parent.permissions.clone();
    drop(parent);
    let reopened = factory.open(&path, &snapshot).unwrap();
    verify(reopened.agent.skills_session().unwrap());
    drop(reopened);
    let child = factory
        .with_parent_permissions(permissions)
        .prepare_subagent(
            &f.catalog,
            SessionIdentity::new("system-child", "first").unwrap(),
            &snapshot,
            SubagentOrigin::from_history("system-parent", "reader", ForkHistory::None, &[])
                .unwrap(),
        )
        .unwrap();
    verify(child.agent.skills_session().unwrap());
}

#[test]
fn existing_parent_and_child_follow_installed_plugin_skills_and_saved_choices() {
    use clew::ToolExecutor;
    use clew::approvals::{ApprovalBroker, ApprovalMode};
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    use clew::{TurnCancellation, local_data_root::LocalDataRoot, skills::SkillsSession};

    let f = Fixture::new();
    let app = LocalDataRoot::new(f.root.join("app"));
    let factory = f.factory.clone().with_skill_environment(SkillEnvironment {
        application: app.clone(),
        home: f.root.join("home"),
        discovery_directory: f.factory.repository.root().to_owned(),
        config_path: app.config_path(),
    });
    let snapshot = ModelSnapshot::prepare(f.model.clone()).unwrap();
    let parent = factory
        .assemble(f.catalog.create("plugin-parent").unwrap(), &snapshot)
        .unwrap();
    let child = factory
        .with_parent_permissions(parent.permissions.clone())
        .with_parent_approval_broker(Some(ApprovalBroker::new(ApprovalMode::Ask, 8)))
        .prepare_subagent(
            &f.catalog,
            SessionIdentity::new("plugin-child", "first").unwrap(),
            &snapshot,
            SubagentOrigin::from_history("plugin-parent", "reader", ForkHistory::None, &[])
                .unwrap(),
        )
        .unwrap();
    let sessions = [
        parent.agent.skills_session().unwrap(),
        child.agent.skills_session().unwrap(),
    ];
    let token = TurnCancellation::new();
    let plugin = clew::plugins::by_id("context7").unwrap();
    let check = |session: &SkillsSession, visible: bool| {
        session.install_catalog(session.discover(&token).unwrap());
        assert_eq!(
            session.render_catalog().unwrap().contains(plugin.skill),
            visible
        );
    };
    for session in &sessions {
        check(session, false);
    }
    for (file, bytes) in plugin.package() {
        let path = plugin.directory(&app).join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let skill = plugin
        .skill_root(&app)
        .join("SKILL.md")
        .canonicalize()
        .unwrap();
    let save = |enabled, disabled: &[PathBuf]| {
        let config = serde_json::json!({
            "plugins":{"installed":{"context7":{"enabled":enabled}}},
            "skills":{"disabled":disabled}
        });
        fs::write(app.config_path(), config.to_string()).unwrap();
    };
    for muted in [false, true, false] {
        save(
            true,
            if muted {
                std::slice::from_ref(&skill)
            } else {
                &[]
            },
        );
        for session in &sessions {
            check(session, !muted);
            assert_eq!(session.read_main(&skill, &token).is_ok(), !muted);
        }
    }
    save(false, &[]);
    for session in &sessions {
        // No new discovery or file notification is needed to reject the old identity.
        assert!(session.read_main(&skill, &token).is_err());
        check(session, false);
    }
    // Inherited permissions and the parent's approval broker allow using
    // granted tools in the child, but do not delegate installation management.
    for (session, allowed) in [(parent, true), (child, false)] {
        let (_, tools, _) = session.agent.into_parts();
        assert_eq!(
            tools
                .specifications()
                .iter()
                .any(|s| s.name() == "manage_plugins"),
            allowed
        );
    }
}

#[test]
fn skills_new_thread_saves_discovery_directory_and_reopen_ignores_new_cwd() {
    let mut fixture = Fixture::new();
    fs::create_dir_all(fixture.root.join("repo/module")).unwrap();
    let directory = fs::canonicalize(fixture.root.join("repo/module")).unwrap();
    let environment = SkillEnvironment {
        application: clew::local_data_root::LocalDataRoot::new(fixture.root.join("app")),
        home: fixture.root.join("home"),
        discovery_directory: directory.clone(),
        config_path: fixture.root.join("absent-config.json"),
    };
    fixture.factory = fixture
        .factory
        .clone()
        .with_skill_environment(environment.clone());
    let runtime = fixture.active();
    let path = runtime.thread_path.unwrap();
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(
        store.skills_discovery_directory(),
        Some(directory.as_path())
    );
    let mut changed = environment.clone();
    changed.discovery_directory = fixture.root.clone();
    assert!(
        changed
            .session(&store, &fixture.factory.startup_settings)
            .is_ok()
    );
    fs::remove_dir(&directory).unwrap();
    assert!(
        changed
            .session(&store, &fixture.factory.startup_settings)
            .is_err()
    );
}

#[test]
fn skills_legacy_thread_uses_bound_root_and_policy_reloads() {
    let fixture = Fixture::new();
    let store = fixture.catalog.create("legacy-skills").unwrap();
    let identity = fixture.root.join("home/method/SKILL.md");
    let environment = SkillEnvironment {
        application: clew::local_data_root::LocalDataRoot::new(fixture.root.join("app")),
        home: fixture.root.join("home"),
        discovery_directory: fixture.root.join("nonexistent"),
        config_path: fixture.root.join("skills-config.json"),
    };
    fs::write(
        &environment.config_path,
        serde_json::json!({"skills":{"disabled":[identity]}}).to_string(),
    )
    .unwrap();
    let session = environment
        .session(&store, &fixture.factory.startup_settings)
        .unwrap();
    assert_eq!(session.disabled(), vec![identity]);
}

#[test]
fn subagent_crash_discovery_is_read_only_and_explicit_reopen_repairs_once() {
    use clew::subagent_catalog::{SubagentCatalog, SubagentRecordState};
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    use std::io::Write;
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    drop(
        fixture
            .factory
            .prepare_subagent(
                &fixture.catalog,
                SessionIdentity::new("child", "crashed").unwrap(),
                &snapshot,
                SubagentOrigin::from_history("parent", "reader", ForkHistory::None, &[]).unwrap(),
            )
            .unwrap(),
    );
    let path = fixture
        .catalog
        .workspace_dir()
        .join("subagents/child.jsonl");
    let events = [
        serde_json::json!({"event":"turn_started"}),
        serde_json::json!({"event":"user_message","content":"previous work"}),
        serde_json::json!({"event":"function_call_batch","calls":[
            {"call_id":1,"provider_call_id":"done","tool_name":"read_file","arguments":"{}"},
            {"call_id":2,"provider_call_id":"unknown","tool_name":"read_file","arguments":"{}"}]}),
        serde_json::json!({"event":"function_call_output","call_id":1,"content":"real evidence","is_error":false}),
    ];
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    for (index, event) in events.into_iter().enumerate() {
        let mut record = serde_json::json!({"schema_version":2,"sequence":index+2,"thread_id":"child","session_id":"crashed","turn_id":1});
        record
            .as_object_mut()
            .unwrap()
            .extend(event.as_object().unwrap().clone());
        writeln!(file, "{record}").unwrap();
    }
    file.sync_all().unwrap();
    drop(file);
    let original = fs::read(&path).unwrap();
    let children = SubagentCatalog::new(&fixture.catalog);
    assert_eq!(
        children.list("parent").unwrap()[0].state,
        SubagentRecordState::Restorable
    );
    assert_eq!(original, fs::read(&path).unwrap());
    let resumed = fixture
        .factory
        .reopen_subagent(
            &fixture.catalog,
            "parent",
            SessionIdentity::new("child", "resumed").unwrap(),
            &snapshot,
        )
        .unwrap();
    assert_eq!(resumed.recovery_events.len(), 2);
    assert!(resumed.recovery_events.iter().any(|event|matches!(event,clew::ThreadRecoveryEvent::CallOutcomeUnknownRecorded{interrupted_session_id,call_id:2,..} if interrupted_session_id=="crashed")));
    let (_, _, history) = resumed.agent.into_parts();
    assert!(history.entries().iter().any(|entry|matches!(entry,clew::HistoryEntry::FunctionCallOutput(output) if output.content()=="real evidence")));
    let repaired = fs::read(&path).unwrap();
    let again = fixture
        .factory
        .reopen_subagent(
            &fixture.catalog,
            "parent",
            SessionIdentity::new("child", "again").unwrap(),
            &snapshot,
        )
        .unwrap();
    assert!(again.recovery_events.is_empty());
    drop(again);
    assert_eq!(repaired, fs::read(&path).unwrap());
    let records: String = String::from_utf8(repaired).unwrap();
    let events: Vec<serde_json::Value> = records
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        events
            .iter()
            .filter(|record| record["event"] == "turn_started")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|record| record["event"] == "interrupted")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|record| record["event"] == "call_outcome_unknown")
            .count(),
        1
    );
}

#[test]
fn subagent_reopen_preserves_thread_and_history_without_starting_a_turn() {
    use clew::subagent_catalog::SubagentCatalog;
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let original = fixture
        .factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("child", "old-session").unwrap(),
            &snapshot,
            SubagentOrigin::from_history(
                "parent",
                "reader",
                ForkHistory::All,
                &[clew::HistoryEntry::UserMessage("ancestor".into())],
            )
            .unwrap(),
        )
        .unwrap();
    let path = fixture
        .catalog
        .workspace_dir()
        .join("subagents/child.jsonl");
    let bytes = fs::read(&path).unwrap();
    assert!(
        fixture
            .factory
            .reopen_subagent(
                &fixture.catalog,
                "parent",
                SessionIdentity::new("child", "new-session").unwrap(),
                &snapshot
            )
            .is_err()
    );
    drop(original);
    let reopened = fixture
        .factory
        .reopen_subagent(
            &fixture.catalog,
            "parent",
            SessionIdentity::new("child", "new-session").unwrap(),
            &snapshot,
        )
        .unwrap();
    assert_eq!(reopened.thread_id, "child");
    assert_eq!(reopened.session_id, "new-session");
    assert_eq!(bytes, fs::read(&path).unwrap());
    assert!(reopened.agent.into_parts().2.entries().iter().any(
        |entry| matches!(entry,clew::HistoryEntry::UserMessage(text) if text.contains("ancestor"))
    ));
    let mut changed = snapshot.clone();
    changed.model.profile_name = "different-profile".into();
    assert!(
        fixture
            .factory
            .reopen_subagent(
                &fixture.catalog,
                "parent",
                SessionIdentity::new("child", "other-session").unwrap(),
                &changed
            )
            .is_err()
    );
    assert!(
        fixture
            .factory
            .reopen_subagent(
                &fixture.catalog,
                "wrong-parent",
                SessionIdentity::new("child", "other-session").unwrap(),
                &snapshot
            )
            .is_err()
    );
    SubagentCatalog::new(&fixture.catalog)
        .close("parent", "child", true)
        .unwrap();
    assert!(
        fixture
            .factory
            .reopen_subagent(
                &fixture.catalog,
                "parent",
                SessionIdentity::new("child", "other-session").unwrap(),
                &snapshot
            )
            .is_err()
    );
}

#[test]
fn subagent_preparation_uses_controlled_storage_and_exact_runtime_identity() {
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let origin = SubagentOrigin::from_history(
        "parent",
        "reader",
        ForkHistory::All,
        &[clew::HistoryEntry::UserMessage("parent question".into())],
    )
    .unwrap();
    let prepared = fixture
        .factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("child", "child-session").unwrap(),
            &snapshot,
            origin,
        )
        .unwrap();
    assert_eq!(prepared.thread_id, "child");
    assert_eq!(prepared.session_id, "child-session");
    let (model, tools, history) = prepared.agent.into_parts();
    assert!(matches!(model, ProductionModel::Custom(_)));
    assert!(
        !clew::ToolExecutor::specifications(&tools)
            .iter()
            .any(|tool| tool.name().contains("agent"))
    );
    assert!(
        history.entries().iter().any(|entry| matches!(entry,
        clew::HistoryEntry::UserMessage(text)
            if text.contains("parent question") && text.contains("Inherited ancestor background")))
    );
    assert!(fixture.catalog.list().unwrap().is_empty());
    let store = JsonlThreadStore::open(
        fixture
            .catalog
            .workspace_dir()
            .join("subagents/child.jsonl"),
    )
    .unwrap();
    assert_eq!(
        store.subagent_origin().unwrap().parent_thread_id(),
        "parent"
    );
    assert_eq!(store.repository().root(), fixture.factory.repository.root());
}

#[test]
fn subagent_preparation_rejects_unsafe_identity_before_creating_storage() {
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    for id in ["../escaped", "child/name", "child.name"] {
        let origin =
            SubagentOrigin::from_history("parent", "reader", ForkHistory::None, &[]).unwrap();
        assert!(
            fixture
                .factory
                .prepare_subagent(
                    &fixture.catalog,
                    SessionIdentity::new(id, "session").unwrap(),
                    &snapshot,
                    origin,
                )
                .is_err()
        );
    }
    assert!(!fixture.catalog.workspace_dir().join("subagents").exists());
}

#[test]
fn subagent_preparation_rejects_foreign_catalog_and_blocked_child_directory() {
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let foreign = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let origin =
        || SubagentOrigin::from_history("parent", "reader", ForkHistory::None, &[]).unwrap();
    assert!(
        fixture
            .factory
            .prepare_subagent(
                &foreign.catalog,
                SessionIdentity::new("child", "session").unwrap(),
                &snapshot,
                origin(),
            )
            .is_err()
    );
    assert!(!foreign.catalog.workspace_dir().join("subagents").exists());
    let blocked = fixture.catalog.workspace_dir().join("subagents");
    fs::write(&blocked, "existing file").unwrap();
    assert!(
        fixture
            .factory
            .prepare_subagent(
                &fixture.catalog,
                SessionIdentity::new("child", "session").unwrap(),
                &snapshot,
                origin(),
            )
            .is_err()
    );
    assert_eq!(fs::read_to_string(blocked).unwrap(), "existing file");
}

#[tokio::test]
async fn subagent_runtime_uses_frozen_startup_disable_without_preparing_a_child() {
    let mut fixture = Fixture::new();
    fixture.factory.startup_settings =
        AppConfig::parse(r#"{"subagents":{"max_agents":0}}"#).unwrap();
    let mut runtime = fixture.factory.subagent_runtime("parent");
    let reloaded = AppConfig::parse(r#"{"subagents":{"max_agents":8}}"#).unwrap();
    assert_eq!(reloaded.max_subagents(), 8);
    let result = runtime
        .create(
            "reader",
            SessionIdentity::new("child", "child-session").unwrap(),
            clew::TurnInput::new("initial", "inspect repository").unwrap(),
            |_| panic!("disabled creation must not prepare models or storage"),
        )
        .await;
    assert_eq!(
        result,
        Err(clew::subagents::SubagentCreationError::CapacityReached)
    );
    assert!(fixture.catalog.list().unwrap().is_empty());
}

#[test]
fn selection_diagnostics_explain_fallback_without_raw_candidate_error() {
    use std::sync::{Arc, Mutex};
    #[derive(Clone)]
    struct Capture(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let output = Capture(Arc::new(Mutex::new(Vec::new())));
    let writer = output.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .without_time()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let fixture = Fixture::new();
        let mut runtime = fixture.active();
        let failure = runtime.choose(&fixture.factory, Err("credential-secret-dont-log".into()));
        assert!(matches!(failure, Err(ModelSelectionError::Restored(_))));
        drop(runtime.take_prepared());
    });
    let text = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("model_selection_started"));
    assert!(text.contains("model_fallback_selected"));
    assert!(text.contains("candidate_failed_previous_restored"));
    assert!(text.contains("operation_id="));
    assert!(!text.contains("credential-secret-dont-log"));
}

struct Fixture {
    root: PathBuf,
    catalog: ConversationCatalog,
    factory: SessionFactory,
    model: ResolvedModel,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(crate::new_runtime_id("runtime-test"));
        fs::create_dir_all(root.join("repo")).unwrap();
        let repository = RepositoryBinding::new(root.join("repo")).unwrap();
        let config = AppConfig::parse(include_str!("../../config.example.json")).unwrap();
        let model = config.resolve_model(Some("strata")).unwrap();
        let catalog = ConversationCatalog::at(root.join("app"), repository.clone()).unwrap();
        let factory = SessionFactory::new(
            repository,
            config.clone(),
            config.execution_runtime(),
            false,
        );
        Self {
            root,
            catalog,
            factory,
            model,
        }
    }
    fn active(&self) -> ModelRuntime {
        let mut runtime = ModelRuntime::new(Some(self.model.clone()));
        runtime
            .start_question(&self.factory, &self.catalog)
            .unwrap();
        drop(runtime.take_prepared());
        runtime
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn changing_startup_default_or_switching_threads_does_not_change_the_target_model() {
    let fixture = Fixture::new();
    let other = fixture
        .factory
        .startup_settings
        .resolve_model(Some("strata-responses"))
        .unwrap();
    let a = fixture.active().thread_path.unwrap();
    let mut second = ModelRuntime::new(Some(other.clone()));
    second
        .start_question(&fixture.factory, &fixture.catalog)
        .unwrap();
    let b = second.thread_path.clone().unwrap();
    drop(second.take_prepared());

    let mut resumed = ModelRuntime::new(Some(other));
    resumed.switch_thread(&fixture.factory, a.clone()).unwrap();
    assert_eq!(resumed.current().unwrap().profile_name, "strata");
    drop(resumed.take_prepared());
    resumed.switch_thread(&fixture.factory, b).unwrap();
    assert_eq!(resumed.current().unwrap().profile_name, "strata-responses");
    drop(resumed.take_prepared());
    resumed.switch_thread(&fixture.factory, a).unwrap();
    assert_eq!(resumed.current().unwrap().profile_name, "strata");
}

#[tokio::test]
async fn resume_without_model_retains_target_until_selection_restores_the_same_thread() {
    struct Reply;
    impl clew::Model for Reply {
        async fn sample(
            &mut self,
            _: clew::ModelRequest,
        ) -> Result<clew::ModelResponse, clew::ModelError> {
            Ok(clew::ModelResponse::final_text("saved answer"))
        }
    }
    let fixture = Fixture::new();
    let store = fixture.catalog.create("resume-target").unwrap();
    ThreadPermissionStore::create(&store, clew::approvals::ApprovalMode::Ask).unwrap();
    let path = store.path().to_owned();
    let mut agent = clew::Agent::new(
        Reply,
        clew::AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("resume-target", "original-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("saved question").await.unwrap();
    drop(agent);
    let original = fs::read(&path).unwrap();
    let mut runtime = ModelRuntime::new(None);

    runtime
        .switch_thread(&fixture.factory, path.clone())
        .unwrap();

    assert_eq!(runtime.thread_path.as_deref(), Some(path.as_path()));
    assert_eq!(runtime.thread_id.as_deref(), Some("resume-target"));
    assert!(!runtime.ready());
    assert!(runtime.take_prepared().is_none());
    runtime
        .choose(&fixture.factory, Ok(fixture.model.clone()))
        .unwrap();
    let prepared = runtime.take_prepared().unwrap();
    assert_eq!(prepared.thread_id, "resume-target");
    assert_ne!(prepared.session_id, "original-session");
    let history = prepared.agent.into_parts().2;
    assert!(history.entries().iter().any(|entry| matches!(entry,
        clew::HistoryEntry::UserMessage(text) if text == "saved question")));
    assert!(history.entries().iter().any(|entry| matches!(entry,
        clew::HistoryEntry::AssistantMessage(text) if text == "saved answer")));
    assert_eq!(runtime.thread_path.as_deref(), Some(path.as_path()));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fixture.catalog.list().unwrap().len(), 1);
}

#[test]
fn resume_rejects_missing_permission_metadata_and_child_threads_with_or_without_model() {
    use clew::subagent_context::{ForkHistory, SubagentOrigin};
    let fixture = Fixture::new();
    let root = fixture.catalog.create("missing-permissions").unwrap();
    let root_path = root.path().to_owned();
    drop(root);
    let child = fixture
        .factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("child", "child-session").unwrap(),
            &ModelSnapshot::prepare(fixture.model.clone()).unwrap(),
            SubagentOrigin::from_history("parent", "reader", ForkHistory::None, &[]).unwrap(),
        )
        .unwrap();
    drop(child);
    let child_path = fixture
        .catalog
        .workspace_dir()
        .join("subagents/child.jsonl");

    for path in [root_path, child_path] {
        let original = fs::read(&path).unwrap();
        for model in [None, Some(fixture.model.clone())] {
            let mut runtime = ModelRuntime::new(model);
            assert!(
                runtime
                    .switch_thread(&fixture.factory, path.clone())
                    .is_err()
            );
            assert!(runtime.thread_id.is_none());
            assert!(runtime.take_prepared().is_none());
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }
}

#[test]
fn subagent_factory_inherits_root_cache_identity() {
    use clew::subagent_context::{ForkHistory, SubagentOrigin};

    let fixture = Fixture::new();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let inherited = fixture
        .factory
        .clone()
        .with_cache_root_thread_id("root-thread")
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("child-thread", "child-session").unwrap(),
            &snapshot,
            SubagentOrigin::from_history("root-thread", "child", ForkHistory::None, &[]).unwrap(),
        )
        .unwrap();
    assert_eq!(inherited.agent.prompt_cache_root_thread_id(), "root-thread");

    let root = fixture
        .factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("root-thread", "root-session").unwrap(),
            &snapshot,
            SubagentOrigin::from_history("other-thread", "root", ForkHistory::None, &[]).unwrap(),
        )
        .unwrap();
    assert_eq!(root.agent.prompt_cache_root_thread_id(), "root-thread");
}

#[test]
fn delete_current_returns_to_lazy_blank_and_keeps_model() {
    let fixture = Fixture::new();
    let mut runtime = fixture.active();
    let path = runtime.thread_path.clone().unwrap();
    let model = runtime.current().unwrap().model.clone();
    assert!(
        runtime
            .delete_conversation(&fixture.factory, &fixture.catalog, &path)
            .unwrap()
            .0
    );
    assert!(!path.exists());
    assert!(runtime.thread_path.is_none());
    assert!(runtime.thread_id.is_none());
    assert!(runtime.take_prepared().is_none());
    assert_eq!(runtime.current().unwrap().model, model);
    runtime.new_conversation();
    assert!(fixture.catalog.list().unwrap().is_empty());
}

#[test]
fn metadata_cleanup_failure_does_not_restore_a_deleted_current_thread() {
    let fixture = Fixture::new();
    let mut runtime = fixture.active();
    let path = runtime.thread_path.clone().unwrap();
    fs::create_dir(path.with_extension("title.json")).unwrap();
    let (current_deleted, warning) = runtime
        .delete_conversation(&fixture.factory, &fixture.catalog, &path)
        .unwrap();
    assert!(current_deleted);
    assert!(
        clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(&warning.unwrap())
            .contains("标题元数据清理失败")
    );
    assert!(runtime.thread_path.is_none());
    assert!(!path.exists());
}

#[test]
fn occupied_other_thread_is_not_deleted_and_current_is_restored() {
    let fixture = Fixture::new();
    let mut runtime = fixture.active();
    let original = runtime.thread_path.clone();
    let other = fixture.catalog.create("occupied").unwrap();
    let path = other.path().to_owned();
    let error = runtime
        .delete_conversation(&fixture.factory, &fixture.catalog, &path)
        .unwrap_err();
    assert!(
        clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(&error)
            .contains("其他窗口")
    );
    assert!(path.exists());
    assert_eq!(runtime.thread_path, original);
    assert!(runtime.take_prepared().is_some());
    drop(other);
    assert!(
        !runtime
            .delete_conversation(&fixture.factory, &fixture.catalog, &path)
            .unwrap()
            .0
    );
    assert!(!path.exists());
    assert_eq!(runtime.thread_path, original);
}

#[test]
fn successful_same_id_apply_publishes_only_after_same_thread_assembly() {
    let fixture = Fixture::new();
    let mut runtime = fixture.active();
    let path = runtime.thread_path.clone();
    let id = runtime.thread_id.clone();
    let mut candidate = fixture.model.clone();
    candidate.model = "new-custom-model".to_owned();
    runtime.choose(&fixture.factory, Ok(candidate)).unwrap();
    assert_eq!(runtime.current().unwrap().model, "new-custom-model");
    assert_eq!(runtime.thread_path, path);
    assert_eq!(runtime.thread_id, id);
    assert!(runtime.ready());
    drop(runtime.take_prepared());
}

#[test]
fn candidate_assembly_failure_rebuilds_old_frozen_configuration_in_a_fresh_session() {
    let fixture = Fixture::new();
    let mut runtime = ModelRuntime::new(Some(fixture.model.clone()));
    runtime
        .start_question(&fixture.factory, &fixture.catalog)
        .unwrap();
    let original = runtime.take_prepared().unwrap();
    let old_session = original.session_id.clone();
    drop(original);
    fixture
        .factory
        .faults
        .borrow_mut()
        .push_back(BuildFault::Assemble);
    let mut candidate = fixture.model.clone();
    candidate.model = "must-not-publish".to_owned();
    let error = runtime
        .choose(&fixture.factory, Ok(candidate))
        .err()
        .unwrap();
    assert!(matches!(error, ModelSelectionError::Restored(_)));
    assert!(error.to_string().contains("原配置"));
    assert_eq!(runtime.current().unwrap().model, fixture.model.model);
    let fallback = runtime.take_prepared().unwrap();
    assert_ne!(fallback.session_id, old_session);
    assert_eq!(Some(&fallback.thread_id), runtime.thread_id.as_ref());
    drop(fallback);
}

#[test]
fn double_failure_retains_research_identity_and_next_question_cannot_create_another_thread() {
    let fixture = Fixture::new();
    let mut runtime = fixture.active();
    let path = runtime.thread_path.clone();
    let id = runtime.thread_id.clone();
    fixture
        .factory
        .faults
        .borrow_mut()
        .extend([BuildFault::Open, BuildFault::Assemble]);
    let failure = runtime
        .choose(&fixture.factory, Ok(fixture.model.clone()))
        .unwrap_err();
    assert!(matches!(failure, ModelSelectionError::RestoreFailed { .. }));
    assert!(failure.to_string().contains("原配置恢复也失败"));
    assert!(!failure.to_string().contains("已用原配置恢复原模型"));
    assert!(!runtime.ready());
    assert!(runtime.take_prepared().is_none());
    assert_eq!(runtime.thread_path, path);
    fixture
        .factory
        .faults
        .borrow_mut()
        .push_back(BuildFault::Open);
    assert!(
        runtime
            .start_question(&fixture.factory, &fixture.catalog)
            .is_err()
    );
    assert_eq!(runtime.thread_path, path);
    assert_eq!(runtime.thread_id, id);
    assert_eq!(fixture.catalog.list().unwrap().len(), 1);
    runtime
        .choose(&fixture.factory, Ok(fixture.model.clone()))
        .unwrap();
    assert!(runtime.error.is_none());
    assert_eq!(runtime.thread_path, path);
    drop(runtime.take_prepared());
}

#[test]
fn credentials_are_resolved_once_and_fallback_never_reads_the_source_again() {
    struct Credentials(std::cell::Cell<u32>);
    impl crate::credentials::CredentialStore for Credentials {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            self.0.set(self.0.get() + 1);
            Ok(Some("frozen-fake-key".to_owned()))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    let fixture = Fixture::new();
    let text = include_str!("../../config.example.json").replace(
        "\"type\": \"none\"",
        "\"type\":\"local_credential\",\"reference\":\"runtime-fake-key-not-in-system-store\"",
    );
    let model = AppConfig::parse(&text)
        .unwrap()
        .resolve_model(Some("strata"))
        .unwrap();
    let credentials = Credentials(std::cell::Cell::new(0));
    let snapshot = ModelSnapshot::prepare_with_credentials(model, &credentials).unwrap();
    assert_eq!(credentials.0.get(), 1);
    let config = snapshot.config.clone();
    let mut runtime = fixture.active();
    runtime.selection = Selection::Frozen(snapshot);
    assert!(
        runtime
            .choose(&fixture.factory, Err("expired confirmation".into()))
            .is_err()
    );
    assert!(runtime.ready());
    assert_eq!(credentials.0.get(), 1);
    let Selection::Frozen(current) = &runtime.selection else {
        panic!()
    };
    assert_eq!(current.config, config);
    assert!(!format!("{:?}", current.config).contains("frozen-fake-key"));
    drop(runtime.take_prepared());
}

#[tokio::test]
async fn reasoning_history_switches_between_sdk_custom_and_plain_history_without_rewriting_threads()
{
    struct Reasoned;
    impl clew::Model for Reasoned {
        async fn sample(
            &mut self,
            _: clew::ModelRequest,
        ) -> Result<clew::ModelResponse, clew::ModelError> {
            Ok(
                clew::ModelResponse::final_text("saved answer").with_state(clew::AssistantState {
                    reasoning: Some(clew::ReasoningState {
                        dialect: clew::ReasoningDialect::Mimo,
                        content: "durable private state".to_owned(),
                    }),
                    text: None,
                    responses: None,
                    gemini: None,
                    anthropic: None,
                    chat: None,
                    process_messages: Vec::new(),
                }),
            )
        }
    }
    struct Fake;
    impl crate::credentials::CredentialStore for Fake {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            Ok(Some("fake-reasoning-key".to_owned()))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    let fixture = Fixture::new();
    let store = fixture.catalog.create("reasoning-thread").unwrap();
    ThreadPermissionStore::create(&store, clew::approvals::ApprovalMode::Ask).unwrap();
    let path = store.path().to_path_buf();
    let mut agent = clew::Agent::new(
        Reasoned,
        clew::AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("reasoning-thread", "first").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("question").await.unwrap();
    drop(agent);
    let before = fs::read(&path).unwrap();
    let mut document: crate::app_config::ConfigFile =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    let service = document.models.services.get_mut("strata").unwrap();
    service.reasoning = Some(clew::ReasoningDeclaration {
        dialect: clew::ReasoningDialect::Mimo,
        supported_levels: Vec::new(),
    });
    let custom = AppConfig::from_document(&document)
        .unwrap()
        .resolve_model(Some("strata"))
        .unwrap();
    let custom = ModelSnapshot::prepare(custom).unwrap();
    let session = fixture.factory.open(&path, &custom).unwrap();
    drop(session);
    let service = document.models.services.get_mut("strata").unwrap();
    service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
    service.reasoning = None;
    service.extra_body = serde_json::json!({});
    service.auth = crate::app_config::Authentication::LocalCredential {
        reference: "fake-reasoning-ref".to_owned(),
    };
    document.models.profiles.remove("strata-responses");
    document
        .models
        .profiles
        .get_mut("strata")
        .unwrap()
        .reasoning = clew::ReasoningPolicy::Enabled { effort: None };
    let sdk = AppConfig::from_document(&document)
        .unwrap()
        .resolve_model(Some("strata"))
        .unwrap();
    let sdk = ModelSnapshot::prepare_with_credentials(sdk, &Fake).unwrap();
    drop(fixture.factory.open(&path, &sdk).unwrap());
    let portable_target = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    drop(fixture.factory.open(&path, &portable_target).unwrap());
    let mut runtime = ModelRuntime::new(None);
    runtime.selection = Selection::Frozen(custom);
    runtime.thread_path = Some(path.clone());
    runtime.thread_id = Some("reasoning-thread".to_owned());
    runtime
        .choose(&fixture.factory, Ok(fixture.model.clone()))
        .unwrap();
    assert!(runtime.ready());
    assert_eq!(runtime.thread_id.as_deref(), Some("reasoning-thread"));
    drop(runtime.take_prepared());
    assert_eq!(fs::read(&path).unwrap(), before);
    let store = fixture.catalog.create("old-thread").unwrap();
    ThreadPermissionStore::create(&store, clew::approvals::ApprovalMode::Ask).unwrap();
    let old_path = store.path().to_path_buf();
    struct Plain(std::collections::VecDeque<clew::ModelResponse>);
    impl clew::Model for Plain {
        async fn sample(
            &mut self,
            _: clew::ModelRequest,
        ) -> Result<clew::ModelResponse, clew::ModelError> {
            Ok(self.0.pop_front().unwrap())
        }
    }
    let model = Plain(std::collections::VecDeque::from([
        clew::ModelResponse::tool_call(clew::ToolCallIntent::new(
            clew::ProviderCallId::new("old-call"),
            "list_files",
            "{}",
        )),
        clew::ModelResponse::final_text("old answer"),
    ]));
    let mut plain = clew::Agent::with_tool_executor(
        model,
        clew::ToolRegistry::new(fixture.factory.repository.clone()),
        clew::AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("old-thread", "plain").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    plain.run_turn("old non-thinking turn").await.unwrap();
    drop(plain);
    let old_before = fs::read(&old_path).unwrap();
    drop(fixture.factory.open(&old_path, &sdk).unwrap());
    assert_eq!(fs::read(&old_path).unwrap(), old_before);
    assert_eq!(fixture.catalog.list().unwrap().len(), 2);
}
#[tokio::test]
async fn native_history_projection_admission_keeps_durable_facts() {
    struct NativeReply;
    impl clew::Model for NativeReply {
        async fn sample(
            &mut self,
            _: clew::ModelRequest,
        ) -> Result<clew::ModelResponse, clew::ModelError> {
            clew::accept_responses_reply(
                clew::ResponsesReplayScope {
                    connection: "fixture-account".to_owned(),
                    endpoint: "https://fixture.invalid/responses".to_owned(),
                    model: "fixture-model".to_owned(),
                },
                serde_json::json!({"id":"response-1", "status":"completed", "output":[
                    {"id":"message-1", "type":"message", "role":"assistant", "status":"completed",
                     "content":[{"type":"output_text", "text":"saved answer"}]}
                ]}),
            )
        }
    }
    let fixture = Fixture::new();
    let store = fixture.catalog.create("native-history").unwrap();
    ThreadPermissionStore::create(&store, clew::approvals::ApprovalMode::Ask).unwrap();
    let path = store.path().to_owned();
    let mut agent = clew::Agent::new(
        NativeReply,
        clew::AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("native-history", "first").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("question").await.unwrap();
    drop(agent);
    let before = fs::read(&path).unwrap();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    drop(fixture.factory.open(&path, &snapshot).unwrap());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn unknown_history_errors_do_not_expose_raw_diagnostics_or_guess_a_reason() {
    let error = SessionPreparationError::History(None);
    assert!(error.to_string().contains("回放校验"));
    assert!(!error.to_string().contains("缺少"));
}

#[test]
fn missing_model_or_missing_credentials_do_not_create_threads() {
    let fixture = Fixture::new();
    let mut runtime = ModelRuntime::new(None);
    assert!(
        runtime
            .start_question(&fixture.factory, &fixture.catalog)
            .is_err()
    );
    assert!(fixture.catalog.list().unwrap().is_empty());
    let variable = crate::new_runtime_id("ABSENT_KEY").replace('-', "_");
    let text = include_str!("../../config.example.json").replace("DEEPSEEK_API_KEY", &variable);
    let model = AppConfig::parse(&text)
        .unwrap()
        .resolve_model(Some("deepseek"))
        .unwrap();
    let mut runtime = ModelRuntime::new(Some(model));
    assert!(
        runtime
            .start_question(&fixture.factory, &fixture.catalog)
            .is_err()
    );
    assert!(fixture.catalog.list().unwrap().is_empty());
    assert!(runtime.thread_path.is_none());
}

#[tokio::test]
#[ignore = "Explicit live MiMo check: reads existing local credential, never changes user config"]
async fn live_mimo_sdk_custom_probes_and_same_thread_switch() {
    let run = async {
        let path = crate::config_store::default_config_path().unwrap();
        let before = fs::read(&path).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let mut document = store.load().unwrap().document.unwrap();
        let (id, profile) = document
            .models
            .profiles
            .iter()
            .find(|(_, profile)| profile.model.to_ascii_lowercase().starts_with("mimo"))
            .map(|(id, profile)| (id.clone(), profile.clone()))
            .expect("existing MiMo profile");
        let service_id = profile.service.clone();
        let service = document.models.services[&service_id].clone();
        assert!(
            matches!(
                service.auth,
                crate::app_config::Authentication::LocalCredential { .. }
            ),
            "live test requires existing protected credential"
        );
        document.models.profiles.clear();
        document.models.profiles.insert(id.clone(), profile);
        document.models.services.clear();
        document.models.services.insert(service_id.clone(), service);
        document.models.default_profile = Some(id.clone());
        document.models.profiles.get_mut(&id).unwrap().protocol = "chat_completions".to_owned();
        document
            .models
            .profiles
            .get_mut(&id)
            .unwrap()
            .max_output_tokens = 2048;
        document
            .models
            .services
            .get_mut(&service_id)
            .unwrap()
            .backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
        document
            .models
            .services
            .get_mut(&service_id)
            .unwrap()
            .extra_body = serde_json::json!({"thinking":{"type":"disabled"}});
        let sdk = AppConfig::from_document(&document)
            .unwrap()
            .resolve_model(Some(&id))
            .unwrap();
        crate::model_probe::run(
            ModelSnapshot::prepare(sdk.clone()).unwrap(),
            crate::model_probe::ProbeKind::Tools,
            clew::TurnCancellation::new(),
        )
        .await
        .expect("live SDK tool roundtrip failed (safe diagnostic)");
        println!("live MiMo SDK tool roundtrip: passed");
        document
            .models
            .services
            .get_mut(&service_id)
            .unwrap()
            .backend = crate::app_config::ServiceBackend::Custom;
        document
            .models
            .profiles
            .get_mut(&id)
            .unwrap()
            .max_output_tokens = 256;
        let custom = AppConfig::from_document(&document)
            .unwrap()
            .resolve_model(Some(&id))
            .unwrap();
        let fixture = Fixture::new();
        let mut runtime = ModelRuntime::new(Some(sdk.clone()));
        runtime
            .start_question(&fixture.factory, &fixture.catalog)
            .unwrap();
        let original_path = runtime.thread_path.clone();
        let original_id = runtime.thread_id.clone();
        for selected in [sdk, custom, runtime.current().unwrap().clone()] {
            runtime.choose(&fixture.factory, Ok(selected)).unwrap();
            let mut prepared = runtime.take_prepared().unwrap();
            let answer = prepared
                .agent
                .run_turn("这是接入切换测试。不要调用工具，只回答 OK。")
                .await
                .expect("live same-Thread question failed");
            assert!(
                answer.content().contains("OK"),
                "live test expected acknowledgment"
            );
            drop(prepared);
            assert_eq!(runtime.thread_path, original_path);
            assert_eq!(runtime.thread_id, original_id);
        }
        assert_eq!(fixture.catalog.list().unwrap().len(), 1);
        assert_eq!(fs::read(&path).unwrap(), before);
        println!(
            "live MiMo SDK -> custom -> SDK: same Thread, 3 fresh Sessions, user config unchanged"
        );
    };
    tokio::time::timeout(std::time::Duration::from_secs(180), run)
        .await
        .expect("live MiMo total 180s deadline exceeded");
}
#[test]
fn sdk_and_custom_keep_the_same_thread_and_failed_switch_restores_the_frozen_backend() {
    struct Fake;
    impl crate::credentials::CredentialStore for Fake {
        fn read(&self, _: &str) -> Result<Option<String>, String> {
            Ok(Some("frozen-sdk-test-key".to_owned()))
        }
        fn create(&self, _: &str) -> Result<String, String> {
            unreachable!()
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            unreachable!()
        }
    }
    let fixture = Fixture::new();
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    document["models"]["services"]["deepseek"]["backend"] = serde_json::json!("deepseek_sdk");
    document["models"]["services"]["deepseek"]["auth"] =
        serde_json::json!({"type":"local_credential","reference":"fake-sdk-reference"});
    let sdk_model = AppConfig::parse(&document.to_string())
        .unwrap()
        .resolve_model(Some("deepseek"))
        .unwrap();
    let sdk = ModelSnapshot::prepare_with_credentials(sdk_model, &Fake).unwrap();
    let child = fixture
        .factory
        .prepare_subagent(
            &fixture.catalog,
            SessionIdentity::new("sdk-child", "sdk-child-session").unwrap(),
            &sdk,
            clew::subagent_context::SubagentOrigin::from_history(
                "parent",
                "sdk-reader",
                clew::subagent_context::ForkHistory::None,
                &[],
            )
            .unwrap(),
        )
        .unwrap();
    let (child_model, _, child_history) = child.agent.into_parts();
    assert!(matches!(child_model, ProductionModel::Sdk(_)));
    assert!(child_history.entries().is_empty());
    let mut runtime = fixture.active();
    let path = runtime.thread_path.clone();
    let id = runtime.thread_id.clone();
    runtime.selection = Selection::Frozen(sdk.clone());
    runtime
        .start_question(&fixture.factory, &fixture.catalog)
        .unwrap();
    assert!(matches!(
        runtime.take_prepared().unwrap().agent.into_model(),
        ProductionModel::Sdk(_)
    ));
    fixture
        .factory
        .faults
        .borrow_mut()
        .push_back(BuildFault::Assemble);
    assert!(
        runtime
            .choose(&fixture.factory, Ok(fixture.model.clone()))
            .is_err()
    );
    let Selection::Frozen(restored) = &runtime.selection else {
        panic!("frozen rollback")
    };
    assert_eq!(restored.config, sdk.config);
    assert!(matches!(
        runtime.take_prepared().unwrap().agent.into_model(),
        ProductionModel::Sdk(_)
    ));
    runtime
        .choose(&fixture.factory, Ok(fixture.model.clone()))
        .unwrap();
    assert!(matches!(
        runtime.take_prepared().unwrap().agent.into_model(),
        ProductionModel::Custom(_)
    ));
    runtime.selection = Selection::Frozen(sdk);
    runtime
        .start_question(&fixture.factory, &fixture.catalog)
        .unwrap();
    assert!(matches!(
        runtime.take_prepared().unwrap().agent.into_model(),
        ProductionModel::Sdk(_)
    ));
    assert_eq!(runtime.thread_path, path);
    assert_eq!(runtime.thread_id, id);
    assert_eq!(fixture.catalog.list().unwrap().len(), 1);
}

#[test]
fn missing_skills_directory_degrades_new_and_reopened_sessions() {
    let mut fixture = Fixture::new();
    let directory = fixture.root.join("repo/transient");
    fs::create_dir(&directory).unwrap();
    fixture.factory = fixture
        .factory
        .clone()
        .with_skill_environment(SkillEnvironment {
            application: clew::local_data_root::LocalDataRoot::new(fixture.root.join("app")),
            home: fixture.root.join("home"),
            discovery_directory: directory.clone(),
            config_path: fixture.root.join("absent.json"),
        });
    let mut runtime = fixture.active();
    fs::remove_dir(&directory).unwrap();
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let prepared = fixture
        .factory
        .open(runtime.thread_path.as_ref().unwrap(), &snapshot)
        .unwrap();
    assert!(prepared.agent.skills_session().is_none());
    assert!(prepared.instruction_notice.is_some());
    drop(prepared);
    runtime = ModelRuntime::new(Some(fixture.model.clone()));
    runtime
        .start_question(&fixture.factory, &fixture.catalog)
        .unwrap();
    let prepared = runtime.take_prepared().unwrap();
    assert!(prepared.instruction_notice.is_some());
    assert!(
        prepared.agent.skills_session().is_some(),
        "new sessions discover at the bound repository root"
    );
}

#[path = "../../tests/fixtures/mcp/http.rs"]
mod mcp_http_fixture;

#[tokio::test]
async fn invalid_optional_mcp_does_not_block_local_tools_or_relax_permissions() {
    use clew::mcp::McpRuntimeStatus;
    use clew::permissions::NetworkPermission;
    use clew::{ToolExecutor, TurnCancellation};
    use mcp_http_fixture::{Reply, Server};
    use serde_json::json;

    let peer = Server::listen(|request| {
        if request.method == "DELETE" {
            return Reply::status("204 No Content", "");
        }
        let result = match request.body["method"].as_str().unwrap() {
            "initialize" => json!({
                "protocolVersion":"2025-11-25",
                "capabilities":{"tools":{}},
                "serverInfo":{"name":"Synthetic healthy sibling","version":"1"}
            }),
            "notifications/initialized" => return Reply::status("202 Accepted", ""),
            "tools/list" => json!({"tools":[{
                "name":"lookup","description":"Fixture read",
                "inputSchema":{"type":"object"}
            }]}),
            method => panic!("unexpected fixture method {method}"),
        };
        Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":result}))
    })
    .await;
    let fixture = Fixture::new();
    let app = fixture.root.join("app");
    let config_path = app.join("config.json");
    fs::write(
        &config_path,
        json!({
            "permissions":{"mode":"ask","network":"deny","include_temp":false},
            "mcp":{"servers":{
                "bad":{"enabled":true,"transport":"streamable_http",
                    "url":"http://example.invalid/mcp","enabled_tools":["lookup"]},
                "healthy":{"enabled":true,"transport":"streamable_http",
                    "url":peer.url("/mcp"),"enabled_tools":["lookup"]}
            }}
        })
        .to_string(),
    )
    .unwrap();
    let factory = fixture
        .factory
        .clone()
        .with_skill_environment(SkillEnvironment {
            application: clew::local_data_root::LocalDataRoot::new(&app),
            home: fixture.root.join("home"),
            discovery_directory: fixture.factory.repository.root().to_path_buf(),
            config_path,
        });
    let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
    let store = fixture.catalog.create("invalid-mcp").unwrap();
    let expected = factory.session_permissions(store.path()).unwrap();
    let prepared = factory.assemble(store, &snapshot).unwrap();
    assert_eq!(prepared.permissions.as_ref(), Some(&expected));
    assert_eq!(expected.network(), NetworkPermission::Deny);
    assert!(!expected.is_unrestricted());
    let runtime = prepared.agent.mcp_runtime_view().unwrap();
    let (_, tools, _) = prepared.agent.into_parts();
    tools
        .prepare_tool_catalog(TurnCancellation::new())
        .unwrap()
        .await;
    let names: Vec<_> = tools
        .specifications()
        .iter()
        .map(|spec| spec.name().to_owned())
        .collect();
    assert!(names.iter().any(|name| name == "read_file"));
    assert!(names.iter().any(|name| name == "mcp__healthy__lookup"));
    assert!(!names.iter().any(|name| name.starts_with("mcp__bad__")));
    assert_eq!(
        runtime(),
        McpRuntimeStatus::Partial {
            server_errors: std::collections::BTreeMap::from([("bad".into(), "McpInvalidConfig")]),
        }
    );
    tools.shutdown_tool_catalog().unwrap().await;
    assert_eq!(
        peer.requests()
            .iter()
            .map(|req| req.body["method"].as_str().unwrap_or("DELETE"))
            .collect::<Vec<_>>(),
        ["initialize", "notifications/initialized", "tools/list"]
    );
    assert!(AppConfig::parse(r#"{"permissions":{"readwrite":["relative"]}}"#).is_err());
    assert!(
        AppConfig::parse(r#"{"mcp":false}"#).is_err(),
        "structural config corruption is not guessed away"
    );
}

#[test]
fn compatible_saved_profile_edit_follows_without_rewriting_history() {
    let mut fixture = Fixture::new();
    let original = fixture.active().thread_path.unwrap();
    let bytes = fs::read(&original).unwrap();
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    document["models"]["profiles"]["strata"]["model"] = "updated-local-model".into();
    document["models"]["profiles"]["strata"]["protocol"] = "responses".into();
    fixture.factory.startup_settings = AppConfig::parse(&document.to_string()).unwrap();
    let mut runtime = ModelRuntime::new(Some(fixture.model.clone()));
    runtime
        .switch_thread(&fixture.factory, original.clone())
        .unwrap();
    assert!(runtime.ready());
    assert_eq!(runtime.current().unwrap().model, "updated-local-model");
    assert_eq!(
        runtime.current().unwrap().access_settings().1,
        clew::ModelProtocol::Responses
    );
    let prepared = runtime.take_prepared().unwrap();
    assert!(prepared.instruction_notice.is_some());
    drop(prepared);
    assert_eq!(fs::read(&original).unwrap(), bytes);

    document["models"]["profiles"]
        .as_object_mut()
        .unwrap()
        .remove("strata");
    fixture.factory.startup_settings = AppConfig::parse(&document.to_string()).unwrap();
    let other = fixture.active().thread_path.unwrap();
    runtime.switch_thread(&fixture.factory, other).unwrap();
    drop(runtime.take_prepared());
    runtime
        .switch_thread(&fixture.factory, original.clone())
        .unwrap();
    assert_eq!(runtime.thread_path.as_deref(), Some(original.as_path()));
    assert!(!runtime.ready());
    assert!(runtime.error.is_some());
    assert_eq!(fs::read(&original).unwrap(), bytes);
}
