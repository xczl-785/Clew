use super::*;

impl SessionFactory {
    pub(crate) fn for_worktree(
        mut self,
        worktree: &clew::worktrees::ManagedWorktree,
    ) -> Result<Self, SessionPreparationError> {
        self.repository = RepositoryBinding::new(&worktree.path)
            .map_err(|e| format!("worktree binding: {e:?}"))?;
        self.inherited_permissions = self
            .inherited_permissions
            .as_ref()
            .map(|permissions| permissions.for_isolated_worktree(&worktree.path))
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(self)
    }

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
        let agent = agent.with_turn_preparation(move |history| {
            let prepared = source.prepare(&startup, history)?;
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
                sampled_context(&current_startup, debug_compact, &snapshot)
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
        let review_state = state.clone();
        let verification = clew::verification::Verification::new(
            environment.application.clone(),
            self.repository.root(),
            agent.session_identity().thread_id().as_str(),
        );
        let verification = if let Some(permissions) = agent.effective_permissions_snapshot() {
            verification.with_reviewer(std::sync::Arc::new(
                clew::verification::ProductionDiffReviewer {
                    config: std::sync::Arc::new(move || {
                        review_state.snapshot.lock().unwrap().config.clone()
                    }),
                    binding: self.repository.clone(),
                    permissions,
                    runtime: self.tool_runtime.clone(),
                },
            ))
        } else {
            verification
        };
        (agent.with_verification(verification), state)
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
            if let Some(environment) = &self.skill_environment {
                broker.bind_policy_store(clew::execpolicy::PolicyStore::new(
                    environment.application.path().join("rules"),
                ));
            }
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
            return Ok((
                permissions.clone(),
                mode,
                self.startup_settings.mcp().clone(),
            ));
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
        environment
            .session_at(
                &self.repository,
                &environment.discovery_directory,
                &self.startup_settings,
            )
            .map(Some)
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
        if (catalog.repository().root() != self.repository.root()
            && !clew::worktrees::binding_belongs_to(&self.repository, catalog.repository(), id))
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
        let prepared_factory;
        if catalog.repository() == &self.repository {
            let path = catalog
                .workspace_dir()
                .join("subagents")
                .join(format!("{}.jsonl", identity.thread_id().as_str()));
            let header = JsonlThreadStore::inspect_header(&path)
                .map_err(|e| format!("child history: {e:?}"))?;
            if header.repository != self.repository {
                let mut worktree =
                    clew::worktrees::ManagedWorktree::for_path(header.repository.root())?
                        .ok_or_else(|| "managed child worktree missing".to_owned())?;
                if !clew::worktrees::binding_belongs_to(
                    &header.repository,
                    catalog.repository(),
                    identity.thread_id().as_str(),
                ) {
                    return Err("child worktree ownership mismatch".to_owned().into());
                }
                worktree.ensure_checkout()?;
                prepared_factory = self.clone().for_worktree(&worktree)?;
                return prepared_factory.reopen_subagent(catalog, parent, identity, snapshot);
            }
        } else if !clew::worktrees::binding_belongs_to(
            &self.repository,
            catalog.repository(),
            identity.thread_id().as_str(),
        ) {
            return Err("subagent catalog repository mismatch".to_owned().into());
        }
        let children = SubagentCatalog::new(catalog);
        let entry = children.lookup(parent, identity.thread_id().as_str())?;
        if entry.state != SubagentRecordState::Restorable {
            return Err(format!("subagent is not restorable: {:?}", entry.state).into());
        }
        if entry.model.as_ref().is_none_or(|saved| {
            saved.profile_name != snapshot.model.profile_name
                || saved.service_id != snapshot.model.service_id
        }) {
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
        let followed = entry.model.as_ref().is_some_and(|saved| {
            saved.model != snapshot.model.model
                || saved.protocol != snapshot.model.access_settings().1
        });
        let mut prepared =
            self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Saved)?;
        if followed {
            prepared.instruction_notice = Some(Text::Lines(
                prepared
                    .instruction_notice
                    .take()
                    .into_iter()
                    .chain(Some(
                        messages::runtime_profile_followed(snapshot.model.display_name.clone())
                            .into(),
                    ))
                    .collect(),
            ));
        }
        Ok(prepared)
    }

    pub(super) fn assemble(
        &self,
        store: JsonlThreadStore,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, SessionPreparationError> {
        let identity = SessionIdentity::new(store.thread_id(), crate::new_runtime_id("session"))
            .expect("generated session identity");
        self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Create)
    }

    pub(super) fn assemble_with_identity(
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
        let mut notices: Vec<Text> = Vec::new();
        if store
            .working_model_selection()
            .or_else(|| store.last_sampled_model_identity())
            .is_some_and(|saved| {
                saved.profile_name == snapshot.model.profile_name
                    && (saved.model != snapshot.model.model
                        || saved.protocol != snapshot.model.access_settings().1)
            })
        {
            notices.push(
                messages::runtime_profile_followed(snapshot.model.display_name.clone()).into(),
            );
        }
        let tools = if let Some(environment) = &self.skill_environment {
            if store.skills_discovery_directory().is_none() {
                // Legacy records intentionally use the repository root, never this process cwd.
                let directory = store.repository().root().to_owned();
                store
                    .ensure_skills_discovery_directory(&directory)
                    .map_err(|error| format!("skills discovery metadata failed: {error:?}"))?;
            }
            let tools = ToolRegistry::new(self.repository.clone())
                .with_project_memory(&environment.application);
            match environment.session(&store, &self.startup_settings) {
                Ok(skills) => tools.with_skills(skills),
                Err(error) => {
                    notices.push(messages::runtime_optional_unavailable("Skills", error).into());
                    tools
                }
            }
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
        let command_adapter = {
            #[cfg(all(test, windows))]
            let adapter = match std::env::var_os("MXC_TEST_HELPER") {
                Some(path) => {
                    clew::restricted_execution::ExecutionAdapter::from_helper(path.into())
                }
                None => clew::restricted_execution::ExecutionAdapter::installed(),
            };
            #[cfg(not(all(test, windows)))]
            let adapter = clew::restricted_execution::ExecutionAdapter::installed();
            adapter.map_err(|_| "restricted execution backend location unavailable".to_owned())?
        };
        #[cfg(any(windows, target_os = "macos"))]
        let tools = tools
            .with_command_execution(permissions.clone(), command_adapter)
            .map_err(|_| "command execution environment unavailable".to_owned())?;
        let instruction_discovery = self.instruction_discovery()?;
        let (tools, instruction_error) = tools
            .with_instruction_discovery(instruction_discovery.clone())
            .with_optional_instructions(self.global_instruction_source.clone());
        if let Some(error) = instruction_error {
            notices.push(
                messages::runtime_optional_unavailable("Project instructions", error.to_string())
                    .into(),
            );
        }
        if let Some(notice) = instruction_notice(tools.project_instructions()) {
            notices.push(notice);
        }
        let tools = self.install_approvals(
            tools,
            &identity,
            approval_mode,
            &snapshot.config,
            &permissions,
            mode_store,
        );
        // Managed children use the parent's trusted settings and policy, but
        // each Session owns its connections, catalog tickets and approvals.
        let base_tools = tools.clone();
        let tools_result = (|| -> Result<ToolRegistry, SessionPreparationError> {
            let tools = if store.subagent_origin().is_none()
                || (self.inherited_permissions.is_some()
                    && self.inherited_approval_broker.is_some())
            {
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
                    // Only root-session directory publication reads current
                    // authorization state. Immediate tool-admission checks must
                    // not query the credential store for display-only facts.
                    let application = environment.application.clone();
                    // Managed children may use granted services, but never change
                    // their parent's plugin installation through the model.
                    let tools = if store.subagent_origin().is_none() {
                        tools.with_plugin_management(crate::plugin_management::agent_management(
                            config.clone(),
                            application.clone(),
                        ))
                    } else {
                        tools
                    };
                    let hints: Option<clew::mcp::McpDirectoryHintsSource> =
                        store.subagent_origin().is_none().then(|| {
                            let config = config.clone();
                            let application = application.clone();
                            let auth = auth.clone();
                            std::sync::Arc::new(move || {
                                config
                                    .ensure_writable()
                                    .ok()
                                    .and_then(|()| config.load_unobserved().ok())
                                    .and_then(|snapshot| snapshot.document.ok())
                                    .map_or_else(Vec::new, |doc| {
                                        crate::plugin_management::mcp_directory_hints(
                                            &doc,
                                            &application,
                                            &auth,
                                        )
                                    })
                            }) as clew::mcp::McpDirectoryHintsSource
                        });
                    let trial_config = config.clone();
                    let trial_root = application.clone();
                    let source = std::sync::Arc::new(move || {
                        use clew::mcp::McpError;
                        config
                            .ensure_writable()
                            .map_err(|_| McpError::InvalidConfig)
                            .and_then(|()| {
                                config.load_unobserved().map_err(|_| McpError::Unavailable)
                            })
                            .and_then(|snapshot| {
                                snapshot.document.map_err(|_| McpError::InvalidConfig)
                            })
                            .map(|doc| {
                                crate::plugin_management::effective_mcp(&doc, Some(&application))
                            })
                    });
                    let mcp = source().unwrap_or(mcp);
                    tools
                        .with_mcp_config_source(mcp, Some(auth), source)
                        .map(|tools| {
                            let tools = tools.with_plugin_trials(std::sync::Arc::new(
                                move |server, binding| {
                                    let clew::mcp::McpOwner::ExternalPlugin(id) = &binding.owner
                                    else {
                                        return None;
                                    };
                                    let doc = trial_config.load_unobserved().ok()?.document.ok()?;
                                    let installed = doc.plugins.external.get(id)?;
                                    if installed.recovery.is_none()
                                        || !installed.enabled
                                        || crate::plugin_management::effective_mcp(
                                            &doc,
                                            Some(&trial_root),
                                        )
                                        .servers
                                        .get(server)
                                            != Some(binding)
                                    {
                                        return None;
                                    }
                                    let (id, digest, server, root) = (
                                        id.clone(),
                                        installed.digest.clone(),
                                        server.to_owned(),
                                        trial_root.clone(),
                                    );
                                    Some(Box::new(move || {
                                        if clew::plugins::record_external_success(
                                            &root, &id, &digest, &server,
                                        )
                                        .is_err()
                                        {
                                            tracing::warn!(
                                                event = "external_plugin_trial_not_saved"
                                            );
                                        }
                                    }))
                                },
                            ));
                            if let Some(hints) = hints {
                                tools.with_mcp_directory_hints(hints)
                            } else {
                                tools
                            }
                        })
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
            Ok(tools)
        })();
        let tools = match tools_result {
            Ok(tools) => tools,
            Err(error) => {
                notices.push(messages::runtime_optional_unavailable("MCP", error.message()).into());
                base_tools
            }
        };
        let instruction_notice = (!notices.is_empty()).then_some(Text::Lines(notices));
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
        let agent = if let Some(environment) = &self.skill_environment {
            agent.with_hooks(clew::hooks::HookManager::new(
                environment.application.clone(),
                self.repository.root(),
            ))
        } else {
            agent
        };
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

/// Some discovered providers have no token budget yet. Keep startup usable with
/// the conservative 200k context / 32k output reservation, rather than panicking.
fn sampled_context(
    settings: &AppConfig,
    debug_compact: bool,
    snapshot: &ModelSnapshot,
) -> clew::SampledModelContext {
    clew::SampledModelContext {
        model: snapshot.saved_identity(),
        input_capacity: crate::execution_limits_for_model(settings, debug_compact, &snapshot.model)
            .input_capacity_tokens()
            .unwrap_or(200_000 - 32_000),
    }
}

#[cfg(test)]
mod capacity_tests {
    use super::*;
    #[test]
    fn unknown_capacity_keeps_a_safe_sampling_context() {
        let settings = AppConfig::parse(include_str!("../../config.example.json")).unwrap();
        let mut model = settings.resolve_model(Some("strata")).unwrap();
        model.context_window_tokens = 0;
        let snapshot = ModelSnapshot::prepare(model).unwrap();
        assert_eq!(
            sampled_context(&settings, false, &snapshot).input_capacity,
            168_000
        );
    }
}
