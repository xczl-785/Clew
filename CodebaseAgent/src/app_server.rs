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
use server::Transport;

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
        // There is only one successful lazy open. State is moved into that
        // session port so a transport request cannot open a second writer.
        let mut staged = Some((&mut app, &mut owners));
        server::serve(transport, already_open, || {
            let captured = staged.take();
            async move {
                let (app, owners) = captured.ok_or("session_unavailable")?;
                {
                    let mut management = app.management.lock().unwrap();
                    management.publish_current(
                        app.runtime.current(),
                        app.runtime.ready(),
                        app.runtime.error.as_ref(),
                    );
                    management.poll();
                    management.can_submit().map_err(|_| "model_unavailable")?;
                }
                app.runtime
                    .start_question(&app.factory, &app.catalog)
                    .map_err(|_| "session_unavailable")?;
                let prepared = app.runtime.take_prepared().ok_or("session_unavailable")?;
                let session = app
                    .attach(prepared, owners, locale)
                    .await
                    .map_err(|_| "session_unavailable")?;
                Ok(SessionPort::new(session.agent).with_turn_model(session.turn_model))
            }
        })
        .await
        .map_err(|error| error.to_string())
    }
    .await;
    crate::application_host::shutdown(&app.tool_runtime, &mut owners).await;
    result
}

#[cfg(test)]
mod tests;
