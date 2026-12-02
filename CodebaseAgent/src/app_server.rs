//! Opt-in, same-user local application transport; never listens on a socket.
mod server;
use codebase_agent::app_server_client::wire;

use crate::{
    StartupTarget, app_config,
    application_host::{SessionPort, StartupSession},
    model_management::ModelManagement,
    subagent_tools::CollaborationOwner,
};
use codebase_agent::{i18n::LocaleSnapshot, local_data_root::LocalDataRoot};
use serde_json::{Value, json};
use server::{SessionLifecycle, Transport};

type LivePort = SessionPort<
    codebase_agent::ProductionModel,
    crate::subagent_tools::SubagentTools<codebase_agent::ToolRegistry>,
    codebase_agent::ModelCompactor<codebase_agent::ProductionModel>,
>;

struct Host<'app, 'data> {
    app: &'app mut StartupSession<'data>,
    owners: &'app mut CollaborationOwner,
    locale: &'app LocaleSnapshot,
}
impl Host<'_, '_> {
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
            SessionPort::new(session.agent).with_turn_model(session.turn_model),
        ))
    }
}
impl
    SessionLifecycle<
        codebase_agent::ProductionModel,
        crate::subagent_tools::SubagentTools<codebase_agent::ToolRegistry>,
        codebase_agent::ModelCompactor<codebase_agent::ProductionModel>,
    > for Host<'_, '_>
{
    fn working_model(&self) -> Option<Value> {
        self.app
            .runtime
            .current()
            .map(crate::model_management::desktop_working_model)
    }

    fn workspace_skills(
        &self,
    ) -> Result<
        (
            codebase_agent::skills::SkillsSession,
            codebase_agent::ToolExecutionRuntime,
        ),
        &'static str,
    > {
        let session = self
            .app
            .factory
            .workspace_skills()
            .map_err(|_| "skill_catalog_unavailable")?
            .ok_or("skill_catalog_unavailable")?;
        Ok((session, self.app.factory.tool_runtime()))
    }

    async fn prepare(&mut self) -> Result<LivePort, &'static str> {
        {
            let mut management = self.app.management.lock().unwrap();
            management.publish_current(
                self.app.runtime.current(),
                self.app.runtime.ready(),
                self.app.runtime.error.as_ref(),
            );
            management.poll();
            management.can_submit().map_err(|_| "model_unavailable")?;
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
        reasoning: Option<codebase_agent::ReasoningPolicy>,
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
) -> Result<(), String> {
    let mut app = StartupSession::open(
        target.repository,
        target.resume_path,
        target.arguments.resume_id.as_deref(),
        target.arguments.debug_compact,
        management,
        selected,
        data_root,
        locale,
    )?;
    let mut owners = CollaborationOwner::default();
    let result = async {
        let already_open = if let Some(prepared) = app.runtime.take_prepared() {
            let session = app.attach(prepared, &mut owners, locale).await?;
            Some(SessionPort::new(session.agent).with_turn_model(session.turn_model))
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
            .bind_files(files);
        server::serve_with_lifecycle(
            transport,
            already_open,
            Host {
                app: &mut app,
                owners: &mut owners,
                locale,
            },
        )
        .await
        .map_err(|error| error.to_string())
    }
    .await;
    crate::application_host::shutdown(&app.tool_runtime, &mut owners).await;
    result
}

#[cfg(test)]
mod tests;
