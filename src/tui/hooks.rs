//! Explicit local management commands. Nothing in model text can invoke this UI.
use super::*;
pub(super) fn manage(state: &mut TuiState, command: &str, managed: Option<&ManagedTuiContext>) {
    let root = managed
        .and_then(|m| m.catalog.workspace_dir().parent()?.parent())
        .map(|p| clew::local_data_root::LocalDataRoot::new(p.to_path_buf()))
        .or_else(|| clew::local_data_root::LocalDataRoot::resolve().ok());
    let Some(root) = root else {
        state.notify_local(LocalNotice::UrgentError(
            "Hooks: application directory unavailable".into(),
        ));
        return;
    };
    let manager = clew::hooks::HookManager::new(root, &state.repository_root);
    let words: Vec<_> = command.split_whitespace().collect();
    use clew::hooks::HookAction;
    let action = match words.as_slice() {
        ["/hooks"] => None,
        ["/hooks", "trust", layer, hash] => Some(HookAction::Trust {
            layer: (*layer).into(),
            hash: (*hash).into(),
        }),
        ["/hooks", "revoke", layer] => Some(HookAction::Revoke {
            layer: (*layer).into(),
        }),
        ["/hooks", "enable", layer] => Some(HookAction::Enable {
            layer: (*layer).into(),
            enabled: true,
        }),
        ["/hooks", "disable", layer] => Some(HookAction::Enable {
            layer: (*layer).into(),
            enabled: false,
        }),
        _ => {
            state.notify_local(LocalNotice::UrgentError("Usage: /hooks | /hooks trust <layer> <hash> | /hooks revoke <layer> | /hooks enable|disable <layer>".into()));
            return;
        }
    };
    let sources = match action {
        Some(action) => manager.change(action),
        None => Ok(manager.sources()),
    };
    match sources {
        Err(error) => state.notify_local(LocalNotice::UrgentError(
            format!("Hooks: {error}; refresh /hooks and review current content.").into(),
        )),
        Ok(sources) => {
            let mut content = String::from(
                "Hooks · global / project / local\nTrusted scripts run with your local user permissions. Hash trust covers this configuration, not referenced scripts.\n",
            );
            for source in sources {
                content.push_str(&format!(
                    "\n{} · {} · {}\n{}\nSHA256: {}\n{}\n",
                    source.layer,
                    if source.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    },
                    if !source.exists {
                        "not configured"
                    } else if source.trusted {
                        "trusted"
                    } else {
                        "REVIEW REQUIRED"
                    },
                    source.path,
                    source.hash,
                    source.content
                ));
                if let Some(problem) = source.problem {
                    content.push_str(&format!("{problem}\n"));
                }
                if source.exists && !source.trusted {
                    content.push_str(&format!(
                        "After reviewing: /hooks trust {} {}\n",
                        source.layer, source.hash
                    ));
                }
            }
            content.push_str("\n/hooks revoke project · /hooks disable global · /hooks enable global\nChanges apply immediately to existing sessions; changed project content requires new trust.");
            state.notify_local(LocalNotice::Notice(content.into()));
        }
    }
}
