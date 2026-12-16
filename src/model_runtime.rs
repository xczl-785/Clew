use clew::i18n::{Text, messages};
// Concrete managed-session preparation and commit. One frozen configuration owns both clients.

use crate::app_config::{AppConfig, ResolvedModel};
use clew::{
    Agent, ConversationCatalog, JsonlThreadStore, ModelCompactor, ModelRetryPolicy,
    ProductionModel, ProductionModelConfig, RepositoryBinding, SessionIdentity,
    ThreadPermissionStore, ToolExecutionRuntime, ToolExecutor, ToolRegistry,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(crate) enum SessionPreparationError {
    History(Option<clew::ModelErrorReason>),
    ThreadAlreadyActive,
    Other(Text),
}

/// Recovery diagnostics keep their existing localized rendering; startup can
/// also carry the concrete writer-lock reason to its process boundary.
pub(crate) enum ThreadSwitchFailure {
    ThreadAlreadyActive(Text),
    Other(Text),
}
impl ThreadSwitchFailure {
    pub(crate) fn into_message(self) -> Text {
        match self {
            Self::ThreadAlreadyActive(message) | Self::Other(message) => message,
        }
    }
}

/// Load the same permission inputs for a managed session and for project-only
/// file completion. Neither operation derives policy from repository config.
fn managed_permission_settings(
    repository: &RepositoryBinding,
    application: &clew::local_data_root::LocalDataRoot,
    config_path: &Path,
) -> Result<(AppConfig, Vec<PathBuf>), SessionPreparationError> {
    let store = crate::config_store::ConfigStore::new(config_path, Some(repository.root()))
        .map_err(SessionPreparationError::from)?;
    store
        .ensure_writable()
        .map_err(|_| "permission configuration must be outside the workspace".to_owned())?;
    let mut protected = vec![application.path().to_path_buf()];
    protected.extend(store.command_protected_paths());
    protected.push(crate::siwc_management::accounts_root(config_path));
    let settings = match std::fs::read_to_string(config_path) {
        Ok(text) => AppConfig::parse_text(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => AppConfig::parse_text("{}")?,
        Err(_) => return Err("permission configuration unavailable".to_owned().into()),
    };
    Ok((settings, protected))
}

fn resolve_session_permissions(
    repository: &RepositoryBinding,
    settings: &AppConfig,
    history_path: &Path,
    mut protected: Vec<PathBuf>,
) -> Result<clew::permissions::EffectivePermissions, SessionPreparationError> {
    if let Some(directory) = history_path.parent() {
        protected.push(directory.to_path_buf());
    }
    let executable =
        std::env::current_exe().map_err(|_| "application location unavailable".to_owned())?;
    if let Some(directory) = executable.parent() {
        protected.push(directory.to_path_buf());
    }
    let mut permissions = settings.permissions().clone();
    permissions.mode = clew::approvals::ApprovalMode::Ask;
    permissions
        .resolve(repository.root(), &protected)
        .map_err(|error| error.to_string().into())
}

/// Initialize a managed top-level conversation without inheriting any
/// current session override or remembered approval from its dispatch source.
/// The target policy is composed from the same installed config and protected
/// paths as an ordinary managed session; the target writer later opens it.
pub(crate) fn initialize_new_root_permission_mode(
    store: &JsonlThreadStore,
    application: &clew::local_data_root::LocalDataRoot,
    config_path: &Path,
) -> Result<(), SessionPreparationError> {
    let repository = store.repository();
    let (settings, protected) = managed_permission_settings(repository, application, config_path)?;
    resolve_session_permissions(repository, &settings, store.path(), protected)?;
    ThreadPermissionStore::create(store, settings.permissions().mode)
        .map_err(|error| format!("thread permission settings unavailable: {error:?}"))?;
    Ok(())
}

pub(crate) fn preview_file_search_source(
    repository: RepositoryBinding,
    application: &clew::local_data_root::LocalDataRoot,
    config_path: &Path,
) -> Result<clew::file_search::FileSearchSource, SessionPreparationError> {
    let (settings, protected) = managed_permission_settings(&repository, application, config_path)?;
    let permissions = resolve_session_permissions(
        &repository,
        &settings,
        &application.threads_dir().join("preview"),
        protected,
    )?;
    clew::file_search::FileSearchSource::new(repository, permissions)
        .map_err(|error| format!("{error:?}").into())
}

impl From<String> for SessionPreparationError {
    fn from(message: String) -> Self {
        Self::Other(message.into())
    }
}

impl From<Text> for SessionPreparationError {
    fn from(message: Text) -> Self {
        Self::Other(message)
    }
}
impl SessionPreparationError {
    pub fn message(&self) -> clew::i18n::Text {
        use clew::i18n::messages;
        match self {
            Self::Other(error) => error.into(),
            Self::ThreadAlreadyActive => self.to_string().into(),
            Self::History(Some(clew::ModelErrorReason::HistoryProjectionInvalid)) => {
                messages::ui_selection_history_invalid().into()
            }
            Self::History(_) => messages::ui_selection_history_replay().into(),
        }
    }
}
impl std::fmt::Display for SessionPreparationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use clew::ModelErrorReason;
        match self {
            Self::Other(Text::Literal(message)) => f.write_str(message),
            Self::Other(Text::Message(message)) => f.write_str(message.key()),
            Self::Other(Text::Lines(_))=> f.write_str("session preparation failed"),
            Self::ThreadAlreadyActive => f.write_str("thread reopen failed: ThreadAlreadyActive"),
            Self::History(reason) => f.write_str(match reason {
                Some(ModelErrorReason::HistoryProjectionInvalid) =>
                    "当前历史无法安全构造目标请求，请检查历史完整性；原始记录未改写，也可新建对话继续",
                _ => "当前历史未通过所选接入的回放校验；请选择兼容模型，或新建对话",
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ModelSelectionError {
    Rejected(SessionPreparationError),
    Restored(SessionPreparationError),
    RestoreFailed {
        candidate: SessionPreparationError,
        fallback: SessionPreparationError,
        path: PathBuf,
    },
}

impl ModelSelectionError {
    pub fn message(&self) -> clew::i18n::Message {
        use clew::i18n::messages;
        match self {
            Self::Rejected(error) => messages::ui_selection_rejected(error.message()),
            Self::Restored(error) => messages::ui_selection_restored(error.message()),
            Self::RestoreFailed {
                candidate,
                fallback,
                path,
            } => messages::ui_selection_restore_failed(
                candidate.message(),
                fallback.message(),
                path.display().to_string(),
            ),
        }
    }
}
impl std::fmt::Display for ModelSelectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(error) => write!(f, "模型未切换：{error}"),
            Self::Restored(error) => write!(
                f,
                "模型未切换：{error}。已用原配置恢复原模型，原对话记录保留"
            ),
            Self::RestoreFailed {
                candidate,
                fallback,
                path,
            } => write!(
                f,
                "模型未切换：{candidate}。原配置恢复也失败：{fallback}。当前无法继续提问；原对话路径保留：{}。可重新选择模型尝试恢复，或新建对话",
                path.display()
            ),
        }
    }
}

pub(crate) type ManagedAgent =
    Agent<ProductionModel, ToolRegistry, ModelCompactor<ProductionModel>>;

#[derive(Clone)]
pub(crate) struct ModelSnapshot {
    pub model: ResolvedModel,
    pub config: ProductionModelConfig,
}

#[cfg(test)]
mod tests {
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
            SubagentOrigin::from_history("web-parent", "web-child", ForkHistory::None, &[])
                .unwrap();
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
        let config = AppConfig::load(&path)
            .unwrap_or_else(|_| panic!("live configuration could not be loaded"));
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
            SessionIdentity::new(store.thread_id(), crate::new_runtime_id("live-web-session"))
                .unwrap();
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
            .unwrap_or_else(|_| {
                panic!("live model/web tool loop failed; inspect safe diagnostics")
            });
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
            SubagentOrigin::from_history("mac-parent", "mac-child", ForkHistory::None, &[])
                .unwrap();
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
        let factory = fixture.factory.clone().with_global_instruction_source(
            GlobalInstructionSource::Directory(application.clone()),
        );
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
    fn invalid_project_rules_stop_session_preparation_with_localized_error() {
        let fixture = Fixture::new();
        fs::write(
            fixture.factory.repository.root().join("AGENTS.md"),
            [b'x', 0],
        )
        .unwrap();
        let snapshot = ModelSnapshot::prepare(fixture.model.clone()).unwrap();
        let store = fixture.catalog.create("invalid-rules").unwrap();
        let error = fixture
            .factory
            .assemble(store, &snapshot)
            .err()
            .expect("invalid project rules must stop preparation");
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = clew::i18n::LocaleSnapshot::new(language).unwrap();
            let message = locale.text(&error.message());
            assert!(message.contains("AGENTS.md"), "{message}");
            assert!(message.contains("BinaryFile"), "{message}");
        }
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
        let origin = SubagentOrigin::from_history(
            "approval-parent",
            "approval-child",
            ForkHistory::None,
            &[],
        )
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
                include_str!("../assets/system-skills/clew-docs/SKILL.md")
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
                    SubagentOrigin::from_history("parent", "reader", ForkHistory::None, &[])
                        .unwrap(),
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
        assert!(reopened.agent.into_parts().2.entries().iter().any(|entry|matches!(entry,clew::HistoryEntry::UserMessage(text) if text.contains("ancestor"))));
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
        assert!(history.entries().iter().any(|entry| matches!(entry,
            clew::HistoryEntry::UserMessage(text)
                if text.contains("parent question") && text.contains("Inherited ancestor background"))));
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
            let failure =
                runtime.choose(&fixture.factory, Err("credential-secret-dont-log".into()));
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
            let config = AppConfig::parse(include_str!("../config.example.json")).unwrap();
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
                SubagentOrigin::from_history("root-thread", "child", ForkHistory::None, &[])
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(inherited.agent.prompt_cache_root_thread_id(), "root-thread");

        let root = fixture
            .factory
            .prepare_subagent(
                &fixture.catalog,
                SessionIdentity::new("root-thread", "root-session").unwrap(),
                &snapshot,
                SubagentOrigin::from_history("other-thread", "root", ForkHistory::None, &[])
                    .unwrap(),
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
        let text = include_str!("../config.example.json").replace(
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
                Ok(clew::ModelResponse::final_text("saved answer").with_state(
                    clew::AssistantState {
                        reasoning: Some(clew::ReasoningState {
                            dialect: clew::ReasoningDialect::Mimo,
                            content: "durable private state".to_owned(),
                        }),
                        text: None,
                        responses: None,
                        gemini: None,
                        anthropic: None,
                        process_messages: Vec::new(),
                    },
                ))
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
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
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
        let text = include_str!("../config.example.json").replace("DEEPSEEK_API_KEY", &variable);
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
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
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
}

impl ModelSnapshot {
    pub fn saved_identity(&self) -> clew::subagent_catalog::SavedModelIdentity {
        clew::subagent_catalog::SavedModelIdentity {
            profile_name: self.model.profile_name.clone(),
            service_id: self.model.service_id.clone(),
            model: self.model.model.clone(),
            protocol: self.model.access_settings().1,
            reasoning: self.model.reasoning.clone(),
        }
    }
    pub fn prepare(model: ResolvedModel) -> Result<Self, Text> {
        Self::prepare_with_credentials(model, &crate::credentials::SystemCredentials)
    }
    pub fn prepare_with_credentials(
        model: ResolvedModel,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<Self, Text> {
        let config = model.model_config_with_credentials_text(credentials)?;
        // Desktop capability projection uses the same resolved evidence as the
        // connected model transport, not a later reference refresh.
        let model =
            model.with_prepared_image_input(config.image_input(), config.supports_user_images());
        Ok(Self { model, config })
    }
}

/// Resolve the exactly recorded choice, not a different profile with a similar
/// display label. No transport/credential secret is stored in the thread.
pub(crate) fn resolve_thread_working_model(
    settings: &AppConfig,
    config_path: Option<&Path>,
    choice: &clew::subagent_catalog::SavedModelIdentity,
) -> Result<ResolvedModel, Text> {
    let mut model =
        settings.resolve_model_with_reasoning_text(&choice.profile_name, &choice.reasoning)?;
    if model.service_id != choice.service_id
        || model.model != choice.model
        || model.access_settings().1 != choice.protocol
    {
        return Err(messages::runtime_thread_model_reselect().into());
    }
    if let Some(source) = config_path {
        model = model.with_config_source(source);
    }
    Ok(model)
}

pub(crate) struct PreparedSession {
    pub agent: ManagedAgent,
    pub turn_model: crate::turn_model::TurnModelState,
    pub thread_id: String,
    pub session_id: String,
    pub recovery_events: Vec<clew::ThreadRecoveryEvent>,
    pub permissions: Option<clew::permissions::EffectivePermissions>,
    pub instruction_notice: Option<Text>,
    pub instruction_discovery: clew::project_instructions::InstructionDiscovery,
}

pub(crate) fn instruction_notice(
    snapshot: Option<&clew::project_instructions::InstructionSnapshot>,
) -> Option<Text> {
    let paths = snapshot?
        .documents
        .iter()
        .filter(|document| document.truncated)
        .map(|document| document.source.display().to_string())
        .collect::<Vec<_>>();
    (!paths.is_empty())
        .then(|| messages::runtime_project_instructions_truncated(paths.join("\n")).into())
}

#[derive(Clone)]
pub(crate) struct SessionFactory {
    repository: RepositoryBinding,
    startup_settings: AppConfig,
    tool_runtime: ToolExecutionRuntime,
    debug_compact: bool,
    skill_environment: Option<SkillEnvironment>,
    inherited_permissions: Option<clew::permissions::EffectivePermissions>,
    inherited_approval_broker: Option<clew::approvals::ApprovalBroker>,
    initial_approval_mode: Option<clew::approvals::ApprovalMode>,
    global_instruction_source: clew::project_instructions::GlobalInstructionSource,
    inherited_instruction_discovery: Option<clew::project_instructions::InstructionDiscovery>,
    cache_root_thread_id: Option<String>,
    #[cfg(test)]
    faults: std::cell::RefCell<std::collections::VecDeque<BuildFault>>,
}

#[derive(Clone)]
pub(crate) struct SkillEnvironment {
    pub application: clew::local_data_root::LocalDataRoot,
    pub home: PathBuf,
    pub discovery_directory: PathBuf,
    pub config_path: PathBuf,
}

impl SkillEnvironment {
    pub fn session(
        &self,
        store: &JsonlThreadStore,
        settings: &AppConfig,
    ) -> Result<clew::skills::SkillsSession, Text> {
        let current = match std::fs::read_to_string(&self.config_path) {
            Ok(text) => Some(AppConfig::parse_text(&text)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(messages::skills_config_unavailable().into()),
        };
        let settings = current.as_ref().unwrap_or(settings).skills();
        let directory = store
            .skills_discovery_directory()
            .unwrap_or(store.repository().root());
        let canonical = std::fs::canonicalize(directory)
            .map_err(|_| Text::from(messages::skills_discovery_unavailable()))?;
        if canonical != directory
            || !canonical.starts_with(store.repository().root())
            || !canonical.is_dir()
        {
            return Err(messages::skills_discovery_unavailable().into());
        }
        let roots = clew::skills::discover_roots(
            store.repository(),
            directory,
            &self.home,
            &self.application,
            &settings.extra_roots,
        )
        .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
        clew::skills::SkillsSession::new(roots, settings.disabled.clone(), Default::default())
            .inspect(|session| {
                if let Err(error) = session.start_watching() {
                    tracing::warn!(event = "skills_watcher_unavailable", reason = %error);
                }
            })
            .map_err(|error| messages::skills_error(error.to_string()).into())
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
enum BuildFault {
    Open,
    Assemble,
}

#[derive(Clone, Copy)]
enum ThreadPermissionSource {
    Create,
    Saved,
}

impl SessionFactory {
    pub(crate) fn bind_model_source(&self, model: ResolvedModel) -> ResolvedModel {
        match &self.skill_environment {
            Some(environment) => model.with_config_source(&environment.config_path),
            None => model,
        }
    }
    pub(crate) fn current_settings(&self) -> Result<AppConfig, Text> {
        match &self.skill_environment {
            Some(environment) => crate::turn_model::read_settings(&environment.config_path),
            None => Ok(self.startup_settings.clone()),
        }
    }

    pub(crate) fn bind_turn_model<T: ToolExecutor>(
        &self,
        agent: Agent<ProductionModel, T, ModelCompactor<ProductionModel>>,
        snapshot: &ModelSnapshot,
    ) -> (
        Agent<ProductionModel, T, ModelCompactor<ProductionModel>>,
        crate::turn_model::TurnModelState,
    ) {
        let Some(environment) = &self.skill_environment else {
            return (
                agent,
                crate::turn_model::TurnModelState::new(snapshot.clone()),
            );
        };
        let mut source = crate::turn_model::TurnModelSource::new(
            environment.config_path.clone(),
            snapshot,
            self.debug_compact,
        );
        if agent.owns_root_thread() {
            source = source.with_thread_choice(snapshot);
        }
        let state = source.state.clone();
        let startup = self.startup_settings.clone();
        let approval = agent.approval_session();
        let permissions = agent.effective_permissions_snapshot();
        let repository = self.repository.clone();
        let runtime = self.tool_runtime.clone();
        let model_state = state.clone();
        let mut first_turn = true;
        let agent = agent.with_turn_preparation(move || {
            let prepared = source.prepare(&startup)?;
            if (first_turn || prepared.is_some())
                && let (Some(session), Some(permissions)) = (&approval, &permissions)
            {
                let config = model_state.snapshot.lock().unwrap().config.clone();
                session.set_turn_reviewer(std::sync::Arc::new(
                    clew::approvals::model_reviewer::ModelReviewer::new(
                        config,
                        repository.clone(),
                        permissions.read_only_view(),
                        runtime.clone(),
                        96 * 1024,
                    ),
                ));
            }
            first_turn = false;
            Ok(prepared)
        });
        let current_state = state.clone();
        let current_startup = self.startup_settings.clone();
        let prior_state = state.clone();
        let prior_startup = self.startup_settings.clone();
        let prior_path = environment.config_path.clone();
        let debug_compact = self.debug_compact;
        let agent = agent.with_downshift_source(
            move || {
                let snapshot = current_state.snapshot.lock().unwrap();
                clew::SampledModelContext {
                    model: snapshot.saved_identity(),
                    input_capacity: crate::execution_limits_for_model(
                        &current_startup,
                        debug_compact,
                        &snapshot.model,
                    )
                    .input_capacity_tokens()
                    .expect("managed models have a known input capacity"),
                }
            },
            move |old, _capacity| {
                let selected = prior_state.snapshot.lock().unwrap();
                let remembered = prior_state.previous.lock().unwrap();
                crate::turn_model::resolve_downshift_source(
                    &prior_path,
                    old,
                    &selected,
                    remembered.as_ref(),
                    &prior_startup,
                    debug_compact,
                    &crate::credentials::SystemCredentials,
                )
            },
        );
        (agent, state)
    }
    pub fn new(
        repository: RepositoryBinding,
        startup_settings: AppConfig,
        tool_runtime: ToolExecutionRuntime,
        debug_compact: bool,
    ) -> Self {
        Self {
            repository,
            startup_settings,
            tool_runtime,
            debug_compact,
            skill_environment: None,
            inherited_permissions: None,
            inherited_approval_broker: None,
            initial_approval_mode: None,
            global_instruction_source: Default::default(),
            inherited_instruction_discovery: None,
            cache_root_thread_id: None,
            #[cfg(test)]
            faults: Default::default(),
        }
    }

    pub fn with_skill_environment(mut self, environment: SkillEnvironment) -> Self {
        self.skill_environment = Some(environment);
        self
    }

    pub fn with_initial_approval_mode(
        mut self,
        mode: Option<clew::approvals::ApprovalMode>,
    ) -> Self {
        self.initial_approval_mode = mode;
        self
    }

    pub fn with_global_instruction_source(
        mut self,
        source: clew::project_instructions::GlobalInstructionSource,
    ) -> Self {
        self.global_instruction_source = source;
        self
    }

    pub(crate) fn with_initial_parent_global_rules(
        mut self,
        initial: clew::project_instructions::FrozenGlobalInstructions,
    ) -> Self {
        use clew::project_instructions::GlobalInstructionSource;
        if let GlobalInstructionSource::Directory(root) = self.global_instruction_source {
            self.global_instruction_source = GlobalInstructionSource::ChildStart { root, initial };
        }
        self
    }

    pub(crate) fn instruction_discovery(
        &self,
    ) -> Result<clew::project_instructions::InstructionDiscovery, Text> {
        if let Some(discovery) = &self.inherited_instruction_discovery {
            return Ok(discovery.clone());
        }
        let Some(environment) = &self.skill_environment else {
            return Ok(self.startup_settings.project_instructions().clone());
        };
        match std::fs::read_to_string(&environment.config_path) {
            Ok(text) => Ok(AppConfig::parse_text(&text)?.project_instructions().clone()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(_) => Err("project instruction configuration unavailable"
                .to_owned()
                .into()),
        }
    }

    pub(crate) fn with_parent_instruction_discovery(
        mut self,
        discovery: clew::project_instructions::InstructionDiscovery,
    ) -> Self {
        self.inherited_instruction_discovery = Some(discovery);
        self
    }

    pub fn with_parent_permissions(
        mut self,
        permissions: Option<clew::permissions::EffectivePermissions>,
    ) -> Self {
        self.inherited_permissions = permissions;
        self
    }

    /// Children created through this factory inherit the root conversation
    /// identity rather than their own child ThreadId.
    pub fn with_cache_root_thread_id(mut self, thread_id: impl Into<String>) -> Self {
        self.cache_root_thread_id = Some(thread_id.into());
        self
    }

    pub fn parent_permissions(&self) -> Option<&clew::permissions::EffectivePermissions> {
        self.inherited_permissions.as_ref()
    }

    pub fn with_parent_approval_broker(
        mut self,
        broker: Option<clew::approvals::ApprovalBroker>,
    ) -> Self {
        self.inherited_approval_broker = broker;
        self
    }

    pub fn parent_approval_broker(&self) -> Option<clew::approvals::ApprovalBroker> {
        self.inherited_approval_broker.clone()
    }

    pub fn reuse_approval_broker(
        &self,
        mut prepared: PreparedSession,
        broker: clew::approvals::ApprovalBroker,
        config: &clew::ProductionModelConfig,
    ) -> Result<PreparedSession, SessionPreparationError> {
        if broker.mode_store_thread_id().as_deref() != Some(prepared.thread_id.as_str()) {
            return Err("approval permission owner does not match the active thread"
                .to_owned()
                .into());
        }
        if let Some(permissions) = &prepared.permissions {
            broker.set_reviewer(Some(std::sync::Arc::new(
                clew::approvals::model_reviewer::ModelReviewer::new(
                    config.clone(),
                    self.repository.clone(),
                    permissions.read_only_view(),
                    self.tool_runtime.clone(),
                    96 * 1024,
                ),
            )));
        }
        let session = broker.session(&prepared.thread_id, &prepared.session_id);
        prepared.agent = prepared
            .agent
            .map_tool_executor(|tools| tools.with_approvals(session));
        let snapshot = prepared.turn_model.snapshot.lock().unwrap().clone();
        let previous = prepared.turn_model.previous.lock().unwrap().clone();
        (prepared.agent, prepared.turn_model) = self.bind_turn_model(prepared.agent, &snapshot);
        *prepared.turn_model.previous.lock().unwrap() = previous;
        Ok(prepared)
    }

    pub(crate) fn install_approvals(
        &self,
        tools: ToolRegistry,
        identity: &SessionIdentity,
        mode: clew::approvals::ApprovalMode,
        config: &clew::ProductionModelConfig,
        permissions: &clew::permissions::EffectivePermissions,
        mode_store: ThreadPermissionStore,
    ) -> ToolRegistry {
        let broker = self.inherited_approval_broker.clone().unwrap_or_else(|| {
            let broker = clew::approvals::ApprovalBroker::new(mode, 32);
            broker.bind_mode_store(mode_store);
            broker.set_reviewer(Some(std::sync::Arc::new(
                clew::approvals::model_reviewer::ModelReviewer::new(
                    config.clone(),
                    self.repository.clone(),
                    permissions.read_only_view(),
                    self.tool_runtime.clone(),
                    96 * 1024,
                ),
            )));
            broker
        });
        tools.with_approvals(broker.session(
            identity.thread_id().as_str(),
            identity.session_id().as_str(),
        ))
    }

    pub(crate) fn session_permissions(
        &self,
        history_path: &Path,
    ) -> Result<clew::permissions::EffectivePermissions, SessionPreparationError> {
        self.session_policy(history_path)
            .map(|(permissions, _, _)| permissions)
    }

    pub(crate) fn session_initial_approval_mode(
        &self,
        history_path: &Path,
    ) -> Result<clew::approvals::ApprovalMode, SessionPreparationError> {
        self.session_policy(history_path).map(|(_, mode, _)| mode)
    }

    fn session_policy(
        &self,
        history_path: &Path,
    ) -> Result<
        (
            clew::permissions::EffectivePermissions,
            clew::approvals::ApprovalMode,
            clew::mcp::McpConfig,
        ),
        SessionPreparationError,
    > {
        if let Some(permissions) = &self.inherited_permissions {
            let mode = self
                .inherited_approval_broker
                .as_ref()
                .map(|broker| broker.mode_snapshot().0)
                .unwrap_or(self.startup_settings.permissions().mode);
            return Ok((permissions.clone(), mode, Default::default()));
        }
        let (settings, protected) = if let Some(environment) = &self.skill_environment {
            managed_permission_settings(
                &self.repository,
                &environment.application,
                &environment.config_path,
            )?
        } else {
            (self.startup_settings.clone(), Vec::new())
        };
        let mode = self
            .initial_approval_mode
            .unwrap_or(settings.permissions().mode);
        let permissions =
            resolve_session_permissions(&self.repository, &settings, history_path, protected)?;
        Ok((permissions, mode, settings.mcp().clone()))
    }

    pub fn workspace_skills(&self) -> Result<Option<clew::skills::SkillsSession>, Text> {
        let Some(environment) = &self.skill_environment else {
            return Ok(None);
        };
        let current = match std::fs::read_to_string(&environment.config_path) {
            Ok(text) => AppConfig::parse_text(&text)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.startup_settings.clone()
            }
            Err(_) => return Err(messages::skills_config_unavailable().into()),
        };
        let settings = current.skills();
        let roots = clew::skills::discover_roots(
            &self.repository,
            &environment.discovery_directory,
            &environment.home,
            &environment.application,
            &settings.extra_roots,
        )
        .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
        clew::skills::SkillsSession::new(roots, settings.disabled.clone(), Default::default())
            .inspect(|session| {
                if let Err(error) = session.start_watching() {
                    tracing::warn!(event = "skills_watcher_unavailable", reason = %error);
                }
            })
            .map(Some)
            .map_err(|error| messages::skills_error(error.to_string()).into())
    }

    pub fn tool_runtime(&self) -> ToolExecutionRuntime {
        self.tool_runtime.clone()
    }

    pub fn file_search_source(
        &self,
        permissions: clew::permissions::EffectivePermissions,
    ) -> Result<clew::file_search::FileSearchSource, clew::RepositoryError> {
        clew::file_search::FileSearchSource::new(self.repository.clone(), permissions)
    }

    pub fn open(
        &self,
        path: &Path,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, SessionPreparationError> {
        #[cfg(test)]
        let fault = self.faults.borrow_mut().pop_front();
        #[cfg(test)]
        if matches!(fault, Some(BuildFault::Open)) {
            return Err("injected thread reopen failure".to_owned().into());
        }
        let store = JsonlThreadStore::open(path).map_err(|error| match error {
            clew::ThreadStoreError::ThreadArchived => {
                SessionPreparationError::Other(messages::cli_thread_archived().into())
            }
            clew::ThreadStoreError::ThreadAlreadyActive => {
                SessionPreparationError::ThreadAlreadyActive
            }
            other => format!("thread reopen failed: {other:?}").into(),
        })?;
        if store.subagent_origin().is_some() {
            return Err(Text::from(messages::cli_subagent_managed()).into());
        }
        #[cfg(test)]
        if matches!(fault, Some(BuildFault::Assemble)) {
            return Err("injected session assembly failure".to_owned().into());
        }
        let identity = SessionIdentity::new(store.thread_id(), crate::new_runtime_id("session"))
            .expect("generated session identity");
        self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Saved)
    }

    /// The application keeps this owner across parent Turns and model changes.
    #[cfg(test)]
    pub fn subagent_runtime(
        &self,
        parent_thread_id: &str,
    ) -> clew::subagents::SubagentRuntime<
        ProductionModel,
        ToolRegistry,
        ModelCompactor<ProductionModel>,
    > {
        clew::subagents::SubagentRuntime::new(
            parent_thread_id,
            self.startup_settings.max_subagents(),
            self.tool_runtime.clone(),
        )
    }

    pub fn subagent_runtime_for<T: clew::ToolExecutor + Send + 'static>(
        &self,
        parent_thread_id: &str,
    ) -> clew::subagents::SubagentRuntime<ProductionModel, T, ModelCompactor<ProductionModel>> {
        clew::subagents::SubagentRuntime::new(
            parent_thread_id,
            self.startup_settings.max_subagents(),
            self.tool_runtime.clone(),
        )
    }

    /// Called only inside the collaboration owner's admitted creation factory.
    /// `snapshot` is the parent's effective configuration, or a validated override.
    pub fn prepare_subagent(
        &self,
        catalog: &ConversationCatalog,
        identity: SessionIdentity,
        snapshot: &ModelSnapshot,
        origin: clew::subagent_context::SubagentOrigin,
    ) -> Result<PreparedSession, SessionPreparationError> {
        let id = identity.thread_id().as_str();
        if catalog.repository().root() != self.repository.root()
            || id == origin.parent_thread_id()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("invalid subagent identity or repository binding"
                .to_owned()
                .into());
        }
        let workspace = std::fs::canonicalize(catalog.workspace_dir())
            .map_err(|error| format!("subagent workspace unavailable: {error}"))?;
        if workspace != catalog.workspace_dir() || workspace.starts_with(self.repository.root()) {
            return Err("subagent workspace boundary changed".to_owned().into());
        }
        let directory = workspace.join("subagents");
        match std::fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("subagent directory creation failed: {error}").into()),
        }
        let canonical = std::fs::canonicalize(&directory)
            .map_err(|error| format!("subagent directory unavailable: {error}"))?;
        if canonical != directory || !canonical.is_dir() {
            return Err("subagent directory boundary changed".to_owned().into());
        }
        let store = JsonlThreadStore::create_subagent(
            directory.join(format!("{id}.jsonl")),
            id,
            &self.repository,
            origin.clone(),
        )
        .map_err(|error| format!("subagent thread creation failed: {error:?}"))?;
        // A later assembly failure releases the store lock; its durable creation
        // record remains truthful rather than being deleted as if it never existed.
        let prepared =
            self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Create)?;
        clew::subagent_catalog::SubagentCatalog::new(catalog).register(
            origin.parent_thread_id(),
            &prepared.thread_id,
            origin.name(),
            snapshot.saved_identity(),
        )?;
        Ok(prepared)
    }

    pub fn reopen_subagent(
        &self,
        catalog: &ConversationCatalog,
        parent: &str,
        identity: SessionIdentity,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, SessionPreparationError> {
        use clew::subagent_catalog::{SubagentCatalog, SubagentRecordState};
        if catalog.repository() != &self.repository {
            return Err("subagent catalog repository mismatch".to_owned().into());
        }
        let children = SubagentCatalog::new(catalog);
        let entry = children.lookup(parent, identity.thread_id().as_str())?;
        if entry.state != SubagentRecordState::Restorable {
            return Err(format!("subagent is not restorable: {:?}", entry.state).into());
        }
        if entry
            .model
            .as_ref()
            .is_none_or(|saved| saved.profile_name != snapshot.model.profile_name)
        {
            return Err("saved child model identity changed".to_owned().into());
        }
        let store = JsonlThreadStore::open(&entry.path)
            .map_err(|error| format!("subagent reopen failed: {error:?}"))?;
        if store.thread_id() != identity.thread_id().as_str()
            || store.repository() != &self.repository
            || store.subagent_origin().is_none_or(|origin| {
                origin.parent_thread_id() != parent || origin.name() != entry.name
            })
            || children.lookup(parent, &entry.thread_id)?.state != SubagentRecordState::Restorable
        {
            return Err("subagent identity or lifecycle changed during reopen"
                .to_owned()
                .into());
        }
        self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Saved)
    }

    fn assemble(
        &self,
        store: JsonlThreadStore,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, SessionPreparationError> {
        let identity = SessionIdentity::new(store.thread_id(), crate::new_runtime_id("session"))
            .expect("generated session identity");
        self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Create)
    }

    fn assemble_with_identity(
        &self,
        mut store: JsonlThreadStore,
        snapshot: &ModelSnapshot,
        identity: SessionIdentity,
        permission_source: ThreadPermissionSource,
    ) -> Result<PreparedSession, SessionPreparationError> {
        if store.repository().root() != self.repository.root() {
            return Err("thread repository binding changed".to_owned().into());
        }
        snapshot
            .config
            .validate_history(store.restored_history().entries(), true)
            .map_err(|error| SessionPreparationError::History(error.reason()))?;
        let thread_id = store.thread_id().to_owned();
        let recovery_events = store.recovery_events().to_vec();
        let session_id = identity.session_id().as_str().to_owned();
        let model = ProductionModel::new(snapshot.config.clone());
        let usage_identity = clew::usage::UsageModelIdentity {
            service: snapshot.model.service_id.clone(),
            model: snapshot.model.model.clone(),
        };
        let compactor = ModelCompactor::new(ProductionModel::new(snapshot.config.clone()))
            .with_usage_model_identity(usage_identity.clone());
        let limits = crate::execution_limits_for_model(
            &self.startup_settings,
            self.debug_compact,
            &snapshot.model,
        );
        let tools = if let Some(environment) = &self.skill_environment {
            if store.skills_discovery_directory().is_none() {
                // Legacy records intentionally use the repository root, never this process cwd.
                let directory = store.repository().root().to_owned();
                store
                    .ensure_skills_discovery_directory(&directory)
                    .map_err(|error| format!("skills discovery metadata failed: {error:?}"))?;
            }
            ToolRegistry::new(self.repository.clone())
                .with_skills(environment.session(&store, &self.startup_settings)?)
        } else {
            ToolRegistry::new(self.repository.clone())
        };
        let (permissions, initial_mode, mcp) = self.session_policy(store.path())?;
        let mode_store = match permission_source {
            ThreadPermissionSource::Create => ThreadPermissionStore::create(&store, initial_mode),
            ThreadPermissionSource::Saved => ThreadPermissionStore::open(&store),
        }
        .map_err(|error| format!("thread permission settings unavailable: {error:?}"))?;
        // Children remain governed by their live parent's upper bound. Their own
        // metadata is checked on reopen, but never replaces the root broker's owner.
        let approval_mode = self
            .inherited_approval_broker
            .as_ref()
            .map(|broker| broker.mode_snapshot().0)
            .unwrap_or_else(|| mode_store.mode());
        let tools = tools
            .with_permissions(permissions.clone())
            .map_err(|_| "repository permissions unavailable".to_owned())?
            .with_web_retrieval(
                identity.session_id().as_str(),
                std::sync::Arc::new(clew::web::ParallelClient::new()),
            )
            .with_file_editing();
        #[cfg(any(windows, target_os = "macos"))]
        let tools = tools
            .with_command_execution(
                permissions.clone(),
                clew::restricted_execution::ExecutionAdapter::installed()
                    .map_err(|_| "restricted execution backend location unavailable".to_owned())?,
            )
            .map_err(|_| "command execution environment unavailable".to_owned())?;
        let instruction_discovery = self.instruction_discovery()?;
        let tools = tools
            .with_instruction_discovery(instruction_discovery.clone())
            .with_global_instruction_source(self.global_instruction_source.clone())
            .map_err(|error| {
                Text::from(messages::runtime_project_instructions(error.to_string()))
            })?;
        let instruction_notice = instruction_notice(tools.project_instructions());
        let tools = self.install_approvals(
            tools,
            &identity,
            approval_mode,
            &snapshot.config,
            &permissions,
            mode_store,
        );
        let tools = if store.subagent_origin().is_none() {
            // Only this root factory opens the user-local authorization
            // namespace. All saved registrations still use the already-bound
            // repository policy; children and anonymous owners stay unchanged.
            if let Some(environment) = &self.skill_environment {
                let config = crate::config_store::ConfigStore::new(
                    &environment.config_path,
                    Some(self.repository.root()),
                )
                .map_err(|_| "MCP configuration unavailable".to_owned())?;
                let auth = std::sync::Arc::new(crate::mcp_auth::McpAuthVault::system(
                    &environment.application,
                    &config,
                ));
                let source = std::sync::Arc::new(move || {
                    use clew::mcp::McpError;
                    config
                        .ensure_writable()
                        .map_err(|_| McpError::InvalidConfig)?;
                    config
                        .load_unobserved()
                        .map_err(|_| McpError::Unavailable)?
                        .document
                        .map(|doc| doc.mcp)
                        .map_err(|_| McpError::InvalidConfig)
                });
                tools.with_mcp_config_source(mcp, Some(auth), source)
            } else if mcp.has_enabled_servers() {
                tools.with_mcp_config(mcp)
            } else {
                Ok(tools)
            }
            .map_err(|error| {
                SessionPreparationError::from(format!(
                    "MCP configuration unavailable ({})",
                    error.code()
                ))
            })?
        } else {
            tools
        };
        let cache_root_thread_id = self
            .cache_root_thread_id
            .clone()
            .unwrap_or_else(|| identity.thread_id().as_str().to_owned());
        let agent = Agent::with_tool_executor(model, tools, limits, identity)
            .with_usage_model_identity(usage_identity)
            .with_cache_root_thread_id(cache_root_thread_id)
            .with_tool_execution_runtime(self.tool_runtime.clone())
            .with_auto_compactor(compactor, crate::AUTO_COMPACT_THRESHOLD_BYTES)
            .expect("validated auto compaction threshold")
            .with_model_request_timing(snapshot.model.timing())
            .with_model_retry_policy(
                ModelRetryPolicy::new(
                    crate::MODEL_RETRY_ATTEMPTS,
                    crate::MODEL_RETRY_INITIAL_BACKOFF,
                )
                .expect("fixed retry policy"),
            )
            .expect("model timing configured")
            .with_thread_store(store)
            .map_err(|error| format!("session restoration failed: {error:?}"))?;
        let (agent, turn_model) = self.bind_turn_model(agent, snapshot);
        Ok(PreparedSession {
            agent,
            turn_model,
            thread_id,
            session_id,
            recovery_events,
            permissions: Some(permissions),
            instruction_notice,
            instruction_discovery,
        })
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "The single runtime selection owns its configuration by value; transitions are infrequent and both populated variants are large"
)]
enum Selection {
    None,
    Unprepared(ResolvedModel),
    Frozen(ModelSnapshot),
}

pub(crate) struct ModelRuntime {
    selection: Selection,
    startup_selection: Option<ResolvedModel>,
    pub thread_path: Option<PathBuf>,
    pub thread_id: Option<String>,
    prepared: Option<PreparedSession>,
    pub error: Option<Text>,
}

impl ModelRuntime {
    pub(crate) fn adopt_turn_model(&mut self, snapshot: ModelSnapshot) {
        self.selection = Selection::Frozen(snapshot);
    }
    pub fn new(selected: Option<ResolvedModel>) -> Self {
        Self {
            startup_selection: selected.clone(),
            selection: selected.map_or(Selection::None, Selection::Unprepared),
            thread_path: None,
            thread_id: None,
            prepared: None,
            error: None,
        }
    }
    pub fn current(&self) -> Option<&ResolvedModel> {
        match &self.selection {
            Selection::None => None,
            Selection::Unprepared(model) => Some(model),
            Selection::Frozen(snapshot) => Some(&snapshot.model),
        }
    }
    pub fn ready(&self) -> bool {
        matches!(self.selection, Selection::Frozen(_)) && self.error.is_none()
    }
    pub fn snapshot(&self) -> Option<&ModelSnapshot> {
        match &self.selection {
            Selection::Frozen(snapshot) => Some(snapshot),
            _ => None,
        }
    }
    pub fn take_prepared(&mut self) -> Option<PreparedSession> {
        self.prepared.take()
    }

    pub fn new_conversation(&mut self) {
        self.prepared = None;
        self.thread_path = None;
        self.thread_id = None;
        self.error = None;
        self.selection = self
            .startup_selection
            .clone()
            .map_or(Selection::None, Selection::Unprepared);
    }

    pub fn new_conversation_with_default(&mut self, default: Option<ResolvedModel>) {
        self.startup_selection = default;
        self.new_conversation();
    }

    pub fn choose_new_conversation(
        &mut self,
        candidate: Result<ResolvedModel, Text>,
    ) -> Result<(), ModelSelectionError> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("model_selection", operation_id = operation.as_str()).entered();
        tracing::info!(
            event = "model_selection_started",
            stage = "new_conversation"
        );
        let snapshot = candidate
            .and_then(ModelSnapshot::prepare)
            .map_err(|error| {
                tracing::warn!(
                    event = "model_selection_finished",
                    result = "rejected",
                    reason = "candidate_preparation"
                );
                ModelSelectionError::Rejected(error.into())
            })?;
        self.new_conversation();
        self.selection = Selection::Frozen(snapshot);
        tracing::info!(event = "model_selection_finished", result = "accepted");
        Ok(())
    }

    pub fn start_question(
        &mut self,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
    ) -> Result<(), Text> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("session_preparation", operation_id = operation.as_str()).entered();
        tracing::info!(event = "session_preparation_started");
        let result = self.start_question_inner(factory, catalog);
        if result.is_ok() {
            tracing::info!(event = "session_preparation_finished", result = "success");
        } else {
            tracing::error!(
                event = "session_preparation_finished",
                result = "failed",
                reason = "session_unavailable"
            );
        }
        result
    }

    fn start_question_inner(
        &mut self,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
    ) -> Result<(), Text> {
        let snapshot = match &self.selection {
            Selection::None => return Err(messages::runtime_select_first().into()),
            Selection::Unprepared(model) => ModelSnapshot::prepare(model.clone())?,
            Selection::Frozen(snapshot) => snapshot.clone(),
        };
        let result = if let Some(path) = &self.thread_path {
            factory.open(path, &snapshot)
        } else {
            let mut store = catalog
                .create(&crate::new_runtime_id("thread"))
                .map_err(|error| messages::runtime_thread_create(format!("{error:?}")))?;
            if let Some(environment) = &factory.skill_environment {
                let cwd = std::fs::canonicalize(&environment.discovery_directory)
                    .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
                let directory = if cwd.starts_with(factory.repository.root()) {
                    cwd
                } else {
                    factory.repository.root().to_owned()
                };
                store
                    .ensure_skills_discovery_directory(&directory)
                    .map_err(|error| Text::from(messages::skills_error(format!("{error:?}"))))?;
            }
            self.thread_path = Some(store.path().to_owned());
            self.thread_id = Some(store.thread_id().to_owned());
            factory.assemble(store, &snapshot).and_then(|mut prepared| {
                prepared
                    .agent
                    .persist_working_model_selection(snapshot.saved_identity())
                    .map_err(|error| {
                        format!("thread working model could not be saved: {error:?}")
                    })?;
                Ok(prepared)
            })
        };
        match result {
            Ok(prepared) => {
                self.thread_id = Some(prepared.thread_id.clone());
                self.prepared = Some(prepared);
                self.selection = Selection::Frozen(snapshot);
                self.error = None;
                Ok(())
            }
            Err(error) => {
                self.error = Some(error.message().into());
                Err(error.message())
            }
        }
    }

    /// Called only after the UI released its Agent/store. Publish the candidate after assembly.
    pub fn choose(
        &mut self,
        factory: &SessionFactory,
        candidate: Result<ResolvedModel, Text>,
    ) -> Result<(), ModelSelectionError> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("model_selection", operation_id = operation.as_str()).entered();
        tracing::info!(event = "model_selection_started");
        let result = self.choose_inner(factory, candidate);
        match &result {
            Ok(()) => tracing::info!(event = "model_selection_finished", result = "accepted"),
            Err(ModelSelectionError::Rejected(_)) => tracing::warn!(
                event = "model_selection_finished",
                result = "rejected",
                reason = "candidate_preparation"
            ),
            Err(ModelSelectionError::Restored(_)) => tracing::warn!(
                event = "model_selection_finished",
                result = "restored",
                reason = "candidate_failed_previous_restored"
            ),
            Err(ModelSelectionError::RestoreFailed { .. }) => tracing::error!(
                event = "model_selection_finished",
                result = "failed",
                reason = "candidate_and_fallback_failed"
            ),
        }
        result
    }

    fn choose_inner(
        &mut self,
        factory: &SessionFactory,
        candidate: Result<ResolvedModel, Text>,
    ) -> Result<(), ModelSelectionError> {
        let candidate = candidate
            .and_then(ModelSnapshot::prepare)
            .map_err(SessionPreparationError::from);
        if self.thread_path.is_none() {
            let candidate = candidate.map_err(ModelSelectionError::Rejected)?;
            self.selection = Selection::Frozen(candidate);
            self.error = None;
            return Ok(());
        }
        self.prepared = None;
        let path = self.thread_path.as_ref().unwrap().clone();
        let new_session = candidate.and_then(|candidate| {
            factory
                .open(&path, &candidate)
                .map(|prepared| (candidate, prepared))
        });
        match new_session {
            Ok((snapshot, prepared)) => {
                if let Selection::Frozen(previous) = &self.selection {
                    *prepared.turn_model.previous.lock().unwrap() = Some(previous.model.clone());
                }
                self.thread_id = Some(prepared.thread_id.clone());
                self.selection = Selection::Frozen(snapshot);
                self.prepared = Some(prepared);
                self.error = None;
                Ok(())
            }
            Err(candidate_error) => {
                tracing::debug!(
                    event = "model_fallback_selected",
                    reason = "reuse_frozen_configuration"
                );
                let fallback = match &self.selection {
                    Selection::Frozen(old) => factory.open(&path, old),
                    _ => Err(Text::from(messages::runtime_no_fallback()).into()),
                };
                match fallback {
                    Ok(prepared) => {
                        self.thread_id = Some(prepared.thread_id.clone());
                        self.prepared = Some(prepared);
                        self.error = None;
                        Err(ModelSelectionError::Restored(candidate_error))
                    }
                    Err(fallback_error) => {
                        let error = ModelSelectionError::RestoreFailed {
                            candidate: candidate_error,
                            fallback: fallback_error,
                            path,
                        };
                        self.error = Some(error.message().into());
                        Err(error)
                    }
                }
            }
        }
    }

    /// The TUI has released its Agent/store before requesting deletion.
    pub fn delete_conversation(
        &mut self,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
        path: &std::path::Path,
    ) -> Result<(bool, Option<Text>), Text> {
        self.prepared = None;
        let current = self.thread_path.as_deref() == Some(path);
        let target_id = if current {
            self.thread_id.clone()
        } else {
            JsonlThreadStore::inspect(path)
                .ok()
                .map(|entry| entry.thread_id().to_owned())
        };
        let result = if target_id
            .as_deref()
            .is_some_and(|id| factory.tool_runtime.has_running_thread(id))
        {
            Err(Text::from(messages::runtime_tools_running()))
        } else {
            catalog.delete(path, None).map_err(|error| match error {
                clew::ConversationCatalogError::ThreadAlreadyActive => {
                    messages::runtime_other_window().into()
                }
                other => messages::runtime_delete_failed(format!("{other:?}")).into(),
            })
        };
        let result = result.map(|warning| {
            warning
                .map(|kind| Text::from(messages::runtime_delete_title_warning(format!("{kind:?}"))))
        });
        if result.is_ok() && current {
            self.new_conversation();
            return result.map(|warning| (true, warning));
        }
        // Retain the original conversation on failure, and after deleting another row.
        if let Some(old_path) = self.thread_path.clone()
            && let Err(recovery) = self.switch_thread(factory, old_path)
        {
            return Err(match result {
                Ok(_) => messages::runtime_delete_recovery(recovery).into(),
                Err(error) => messages::runtime_operation_recovery(error, recovery).into(),
            });
        }
        result.map(|warning| (false, warning))
    }

    pub fn switch_thread(&mut self, factory: &SessionFactory, path: PathBuf) -> Result<(), Text> {
        self.switch_thread_with_failure(factory, path)
            .map_err(ThreadSwitchFailure::into_message)
    }

    pub(crate) fn switch_thread_with_failure(
        &mut self,
        factory: &SessionFactory,
        path: PathBuf,
    ) -> Result<(), ThreadSwitchFailure> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("conversation_switch", operation_id = operation.as_str()).entered();
        tracing::info!(event = "conversation_switch_started");
        let result = self.switch_thread_inner(factory, path, false);
        if result.is_ok() {
            tracing::info!(event = "conversation_switch_finished", result = "success");
        } else {
            tracing::error!(
                event = "conversation_switch_finished",
                result = "failed",
                reason = "conversation_recovery"
            );
        }
        result
    }

    /// An explicit startup --profile is an intentional override of this thread,
    /// unlike an ambient default or another open conversation's choice.
    pub(crate) fn switch_thread_with_explicit_profile(
        &mut self,
        factory: &SessionFactory,
        path: PathBuf,
    ) -> Result<(), ThreadSwitchFailure> {
        self.switch_thread_inner(factory, path, true)
    }

    fn switch_thread_inner(
        &mut self,
        factory: &SessionFactory,
        path: PathBuf,
        explicit: bool,
    ) -> Result<(), ThreadSwitchFailure> {
        self.prepared = None;
        let result: Result<
            (String, Option<ModelSnapshot>, Option<PreparedSession>),
            SessionPreparationError,
        > = (|| {
            // Read settings and assemble under the same writer; a separate
            // unlocked read could race an accepted selection in another host.
            let store = JsonlThreadStore::open(&path).map_err(|error| match error {
                clew::ThreadStoreError::ThreadArchived => {
                    SessionPreparationError::Other(messages::cli_thread_archived().into())
                }
                clew::ThreadStoreError::ThreadAlreadyActive => {
                    SessionPreparationError::ThreadAlreadyActive
                }
                other => format!("thread reopen failed: {other:?}").into(),
            })?;
            if store.subagent_origin().is_some() {
                return Err(Text::from(messages::cli_subagent_managed()).into());
            }
            if store.repository().root() != factory.repository.root() {
                return Err(Text::from(messages::runtime_binding_changed()).into());
            }
            let thread = store.thread_id().to_owned();
            let saved = store
                .working_model_selection()
                .or_else(|| store.last_sampled_model_identity());
            let snapshot = if explicit {
                self.current()
                    .cloned()
                    .and_then(|model| ModelSnapshot::prepare(model).ok())
            } else if store.working_model_selection_invalid() {
                None
            } else if let Some(saved) = saved {
                let config_path = factory
                    .skill_environment
                    .as_ref()
                    .map(|env| env.config_path.as_path());
                let current = config_path
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|text| AppConfig::parse_text(&text).ok());
                let config = if config_path.is_some() {
                    current.as_ref()
                } else {
                    Some(&factory.startup_settings)
                };
                config
                    .and_then(|config| {
                        resolve_thread_working_model(config, config_path, saved).ok()
                    })
                    .map(|model| crate::apply_debug_model(model, factory.debug_compact))
                    .and_then(|model| ModelSnapshot::prepare(model).ok())
            } else if store.restored_history().entries().is_empty()
                || JsonlThreadStore::fork_origin(&path)
                    .ok()
                    .flatten()
                    .is_some()
            {
                self.startup_selection
                    .clone()
                    .and_then(|model| ModelSnapshot::prepare(model).ok())
            } else {
                None
            };
            if explicit && snapshot.is_none() {
                return Err(Text::from(messages::runtime_thread_model_reselect()).into());
            }
            let Some(snapshot) = snapshot else {
                // Keep the destination open for history and a deliberate
                // reselection. Never fall back to a different model here.
                ThreadPermissionStore::open(&store).map_err(|error| {
                    format!("thread permission settings unavailable: {error:?}")
                })?;
                return Ok((thread, None, None));
            };
            let identity =
                SessionIdentity::new(store.thread_id(), crate::new_runtime_id("session"))
                    .expect("generated session identity");
            let prepared = factory.assemble_with_identity(
                store,
                &snapshot,
                identity,
                ThreadPermissionSource::Saved,
            )?;
            Ok((thread, Some(snapshot), Some(prepared)))
        })();
        match result {
            Ok((thread, snapshot, prepared)) => {
                self.thread_id = Some(thread);
                self.thread_path = Some(path);
                self.error = snapshot
                    .is_none()
                    .then(|| messages::runtime_thread_model_reselect().into());
                self.selection = snapshot.map_or(Selection::None, Selection::Frozen);
                self.prepared = prepared;
                Ok(())
            }
            Err(error) => {
                if let (Some(old_path), Selection::Frozen(snapshot)) =
                    (&self.thread_path, &self.selection)
                {
                    match factory.open(old_path, snapshot) {
                        Ok(prepared) => {
                            self.thread_id = Some(prepared.thread_id.clone());
                            self.prepared = Some(prepared);
                            self.error = None;
                            return Err(ThreadSwitchFailure::Other(
                                messages::runtime_switch_restored(error.message()).into(),
                            ));
                        }
                        Err(fallback_error) => {
                            let message: Text = messages::runtime_switch_recovery(
                                error.message(),
                                fallback_error.message(),
                                old_path.display().to_string(),
                            )
                            .into();
                            self.error = Some(message.clone());
                            return Err(ThreadSwitchFailure::Other(message));
                        }
                    }
                }
                let message: Text =
                    messages::runtime_recovery_path(error.message(), path.display().to_string())
                        .into();
                self.error = Some(message.clone());
                Err(
                    if matches!(error, SessionPreparationError::ThreadAlreadyActive) {
                        ThreadSwitchFailure::ThreadAlreadyActive(message)
                    } else {
                        ThreadSwitchFailure::Other(message)
                    },
                )
            }
        }
    }
}
