//! Opt-in, same-user local application transport; never listens on a socket.
pub(crate) mod activity;
mod children;
#[cfg(test)]
mod collaboration_tests;
mod server;
use clew::app_server_client::wire;

use crate::{
    StartupTarget, app_config,
    application_host::{SessionPort, StartupSession},
    model_management::ModelManagement,
    subagent_tools::CollaborationOwner,
};
use clew::{approvals::ApprovalMode, i18n::LocaleSnapshot, local_data_root::LocalDataRoot};
use serde_json::{Value, json};
use server::{SessionLifecycle, Transport};

// Draft wire versions cannot accidentally match the newly attached broker's
// first version, and remain exactly representable in the renderer.
const DRAFT_PERMISSION_VERSION: u64 = 1 << 48;

type LivePort = SessionPort<
    clew::ProductionModel,
    crate::subagent_tools::SubagentTools<clew::ToolRegistry>,
    clew::ModelCompactor<clew::ProductionModel>,
>;

struct Host<'app, 'data> {
    app: &'app mut StartupSession<'data>,
    owners: &'app mut CollaborationOwner,
    locale: &'app LocaleSnapshot,
    draft_permission_version: u64,
    titles: crate::conversation_title::TitleTasks,
}
impl Host<'_, '_> {
    fn draft_permission(&self) -> Result<(ApprovalMode, u64, bool), &'static str> {
        if self.app.runtime.thread_path.is_some() {
            return Err("permission_unavailable");
        }
        let mode = self
            .app
            .factory
            .session_initial_approval_mode(&self.app.application_root.threads_dir().join("preview"))
            .map_err(|_| "permission_unavailable")?;
        let auto_available = self.can_submit();
        Ok((mode, self.draft_permission_version, auto_available))
    }

    fn can_submit(&self) -> bool {
        let mut management = self.app.management.lock().unwrap();
        management.publish_current(
            self.app.runtime.current(),
            self.app.runtime.ready(),
            self.app.runtime.error.as_ref(),
        );
        management.poll();
        management.can_submit().is_ok()
    }

    async fn attach_prepared(&mut self) -> Result<Option<LivePort>, &'static str> {
        let Some(prepared) = self.app.runtime.take_prepared() else {
            return Ok(None);
        };
        let session = self
            .app
            .attach(prepared, self.owners, self.locale)
            .await
            .map_err(|_| "session_unavailable")?;
        Ok(Some(
            SessionPort::with_startup_notice(
                session.agent,
                session
                    .instruction_notice
                    .as_ref()
                    .map(|text| self.locale.text(text)),
            )
            .with_turn_model(session.turn_model),
        ))
    }
}
impl
    SessionLifecycle<
        clew::ProductionModel,
        crate::subagent_tools::SubagentTools<clew::ToolRegistry>,
        clew::ModelCompactor<clew::ProductionModel>,
    > for Host<'_, '_>
{
    fn collaboration_view(
        &self,
    ) -> Option<(String, crate::subagent_tools::view::CollaborationView)> {
        let parent = self.app.runtime.thread_id.as_ref()?;
        Some((parent.clone(), self.owners.view(parent)?))
    }

    fn working_model(&self) -> Option<Value> {
        self.app
            .runtime
            .current()
            .map(crate::model_management::desktop_working_model)
    }

    fn start_title(&mut self, port: &LivePort, question: &str, answer: &str) {
        let (Some(path), Some(thread), Some(turn_model)) = (
            self.app.runtime.thread_path.clone(),
            self.app.runtime.thread_id.as_deref(),
            port.turn_model(),
        ) else {
            return;
        };
        let config = turn_model.snapshot.lock().unwrap().config.clone();
        self.titles.start_with_config(
            config,
            self.app.catalog.clone(),
            path,
            thread,
            question,
            answer,
        );
    }

    fn draft_permission_state(&self) -> Result<Value, &'static str> {
        self.draft_permission().map(server::permission_view)
    }

    fn set_draft_permission_mode(
        &mut self,
        mode: ApprovalMode,
        version: u64,
    ) -> Result<Value, &'static str> {
        let (_, current_version, auto_available) = self.draft_permission()?;
        if current_version != version {
            return Err("stale_permission_mode");
        }
        if mode == ApprovalMode::Auto && !auto_available {
            return Err("permission_reviewer_unavailable");
        }
        self.app.factory = self
            .app
            .factory
            .clone()
            .with_initial_approval_mode(Some(mode));
        self.draft_permission_version += 1;
        Ok(server::permission_view((
            mode,
            self.draft_permission_version,
            auto_available,
        )))
    }

    fn workspace_skills(
        &self,
    ) -> Result<(clew::skills::SkillsSession, clew::ToolExecutionRuntime), &'static str> {
        let session = self
            .app
            .factory
            .workspace_skills()
            .map_err(|_| "skill_catalog_unavailable")?
            .ok_or("skill_catalog_unavailable")?;
        Ok((session, self.app.factory.tool_runtime()))
    }

    async fn prepare(&mut self) -> Result<LivePort, &'static str> {
        if !self.can_submit() {
            return Err("model_unavailable");
        }
        self.app
            .runtime
            .start_question(&self.app.factory, &self.app.catalog)
            .map_err(|_| "session_unavailable")?;
        self.attach_prepared().await?.ok_or("session_unavailable")
    }

    async fn select_model(
        &mut self,
        port: &mut Option<LivePort>,
        profile: String,
        revision: String,
        reasoning: Option<clew::ReasoningPolicy>,
    ) -> Result<Value, &'static str> {
        let choice = self
            .app
            .management
            .lock()
            .unwrap()
            .desktop_model_choice(profile, &revision, reasoning)?;
        let replaced = port.is_some();
        if let Some(old) = port.take() {
            // Mirror the TUI: retain the last applied turn settings and
            // release the old Agent/writer before preparing the requested one.
            if let Some(snapshot) = old.turn_model() {
                self.app
                    .runtime
                    .adopt_turn_model(snapshot.snapshot.lock().unwrap().clone());
            }
            if let Some(shutdown) = old.shutdown_tool_catalog() {
                shutdown.await;
            }
            drop(old);
        }
        let previous_model = self.app.runtime.snapshot().cloned();
        let outcome = self.app.apply_model_choice(&choice);
        let problem = match self.attach_prepared().await {
            Ok(attached) => {
                *port = attached;
                match outcome {
                    Ok(()) => None,
                    Err(crate::model_runtime::ModelSelectionError::Rejected(_)) => {
                        Some("model_selection_rejected")
                    }
                    Err(crate::model_runtime::ModelSelectionError::Restored(_)) => {
                        Some("model_selection_restored")
                    }
                    Err(crate::model_runtime::ModelSelectionError::RestoreFailed { .. }) => {
                        Some("model_selection_restore_failed")
                    }
                }
            }
            // Core assembly succeeded, but the writer did not attach to the
            // owner's approval scope. No new selection has been committed.
            Err(_) => {
                let recovered = if let (Some(snapshot), Some(path)) =
                    (previous_model, self.app.runtime.thread_path.clone())
                {
                    self.app.runtime.adopt_turn_model(snapshot);
                    if self
                        .app
                        .runtime
                        .switch_thread(&self.app.factory, path)
                        .is_ok()
                    {
                        *port = self.attach_prepared().await.unwrap_or(None);
                    }
                    port.is_some()
                } else {
                    false
                };
                Some(if recovered {
                    "model_selection_restored"
                } else {
                    "model_selection_restore_failed"
                })
            }
        };
        let current = self
            .app
            .runtime
            .current()
            .filter(|_| {
                self.app.runtime.ready()
                    && (self.app.runtime.thread_path.is_none() || port.is_some())
            })
            .map(crate::model_management::desktop_working_model);
        let remembered =
            problem.is_none() && !self.app.management.lock().unwrap().model_memory_unsaved();
        Ok(
            json!({ "workingModel": current, "replaced": replaced, "problem": problem, "remembered": remembered }),
        )
    }
}

pub(crate) async fn run(
    target: StartupTarget,
    management: ModelManagement,
    selected: Option<app_config::ResolvedModel>,
    data_root: Option<&LocalDataRoot>,
    locale: &LocaleSnapshot,
) -> Result<(), crate::ApplicationFailure> {
    let initial_permission_mode = target.arguments.initial_permission_mode;
    let mut app = StartupSession::open(
        target.repository,
        target.resume_path,
        target.arguments.resume_id.as_deref(),
        target.arguments.profile_name.is_some(),
        target.arguments.debug_compact,
        management,
        selected,
        data_root,
        locale,
    )?;
    if let Some(mode) = initial_permission_mode {
        app.factory = app.factory.with_initial_approval_mode(Some(mode));
    }
    let (display, display_requests) = clew::desktop_display::DesktopDisplay::channel();
    app.desktop_display = Some(display.clone());
    let peer_desktop = crate::peer_threads::desktop_peer_host();
    let peer_config_path = app.management.lock().unwrap().view().path.clone();
    let peer_signals = (peer_desktop || crate::peer_threads::test_bridge_requested()).then(|| {
        let (control, receiver) = crate::peer_threads::PeerThreadControl::new(
            app.application_root.clone(),
            std::path::PathBuf::from(&app.repository_root),
            peer_config_path,
            peer_desktop,
        );
        app.peer_threads = Some(control.clone());
        (control, receiver)
    });
    let mut owners = CollaborationOwner::default();
    let result = async {
        let already_open = if let Some(prepared) = app.runtime.take_prepared() {
            let session = app.attach(prepared, &mut owners, locale).await?;
            Some(
                SessionPort::with_startup_notice(
                    session.agent,
                    session
                        .instruction_notice
                        .as_ref()
                        .map(|text| locale.text(text)),
                )
                .with_turn_model(session.turn_model),
            )
        } else {
            None
        };
        // Resolve through the same capability-bound factory as TUI. No model or
        // history is created to enumerate a new project's path suggestions.
        let permissions = match already_open.as_ref() {
            Some(port) => port.effective_permissions_snapshot(),
            None => app
                .factory
                .session_permissions(&app.application_root.threads_dir().join("preview"))
                .ok(),
        };
        let files = permissions
            .and_then(|p| app.factory.file_search_source(p).ok())
            .map(|s| (s, app.factory.tool_runtime()));
        let transport = Transport::stdio()
            .map_err(|error| error.to_string())?
            .bind_identity(app.repository_root.clone(), app.runtime.thread_id.clone())
            .bind_fork_catalog(app.catalog.clone())
            .bind_files(files)
            .bind_desktop_display(display, display_requests)
            .bind_peer_threads(peer_signals);
        server::serve_with_lifecycle(
            transport,
            already_open,
            Host {
                app: &mut app,
                owners: &mut owners,
                locale,
                draft_permission_version: DRAFT_PERMISSION_VERSION,
                titles: Default::default(),
            },
        )
        .await
        .map_err(|error| error.to_string())
    }
    .await;
    crate::application_host::shutdown(&app.tool_runtime, &mut owners).await;
    result.map_err(Into::into)
}

#[cfg(test)]
mod tests;
