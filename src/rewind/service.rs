use super::*;
use crate::{ConversationCatalog, ThreadReadHandle};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewindMode {
    Code,
    CodeAndConversation,
    Conversation,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum RewindCommand {
    List,
    Preview {
        id: String,
        #[serde(default)]
        diff_offset: usize,
    },
    Confirm {
        id: String,
        token: String,
        mode: RewindMode,
        #[serde(default)]
        overwrite: bool,
        target_id: String,
    },
    SetRetention {
        turns: usize,
    },
}
/// Control-plane operation: caller must be idle. Source ownership is verified
/// through the live reader or the existing offline shared lease.
pub fn handle(
    catalog: &ConversationCatalog,
    source: &str,
    live: Option<&ThreadReadHandle>,
    request: RewindCommand,
) -> io::Result<serde_json::Value> {
    let path = catalog.workspace_dir().join(format!("{source}.jsonl"));
    let (points, _lease) = catalog
        .rewind_boundaries(source, live)
        .map_err(|e| error(e.code()))?;
    let store = RewindStore::new(&path, catalog.repository().root());
    let saved = store.list()?;
    match request {
        RewindCommand::List => {
            let mut choices:Vec<serde_json::Value>=saved.iter().filter(|p|p.protection||p.incomplete).map(|p|serde_json::json!({"id":p.id,"label":if p.incomplete {"Recover interrupted Turn (confirmation required)"}else{"Undo last workspace restore"},"files":p.files,"protection":p.protection,"recovery":p.incomplete})).collect();
            choices.extend(points.iter().rev().map(|p|{let saved=saved.iter().find(|s|!s.protection&&!s.incomplete&&s.session==p.session&&s.turn==p.turn);serde_json::json!({"id":saved.map(|s|s.id.clone()).unwrap_or_else(||format!("turn:{}:{}",p.session,p.turn)),"label":p.label,"files":saved.map(|s|s.files),"cutoff":p.cutoff,"protection":false})}));
            let manifest = store.load()?;
            Ok(
                serde_json::json!({"threadId":source,"points":choices,"retention":manifest.retain,"coverage":if manifest.git{"Git: tracked and non-ignored files; ignored caches and submodules excluded"}else{"Non-Git: editing tools only; shell changes are not tracked"}}),
            )
        }
        RewindCommand::SetRetention { turns } => {
            store.set_retention(turns)?;
            Ok(serde_json::json!({"retention":turns}))
        }
        RewindCommand::Preview { id, diff_offset } => {
            if saved.iter().any(|p| p.id == id) {
                let mut preview = store.preview(&id)?;
                if diff_offset > preview.diff.len() || !preview.diff.is_char_boundary(diff_offset) {
                    return Err(error("rewind_invalid_diff_offset"));
                }
                let mut end = (diff_offset + 256 * 1024).min(preview.diff.len());
                while !preview.diff.is_char_boundary(end) {
                    end -= 1;
                }
                let next = (end < preview.diff.len()).then_some(end);
                preview.diff = preview.diff[diff_offset..end].to_owned();
                let mut value = serde_json::to_value(preview)?;
                value["nextDiffOffset"] = serde_json::json!(next);
                Ok(value)
            } else if points
                .iter()
                .any(|p| format!("turn:{}:{}", p.session, p.turn) == id)
            {
                Ok(
                    serde_json::json!({"id":id,"files":[],"diff":"No retained workspace checkpoint. Conversation-only rewind remains available.","conflicts":[],"token":"conversation-only","coverage":"conversation_only"}),
                )
            } else {
                Err(error("rewind_checkpoint_unavailable"))
            }
        }
        RewindCommand::Confirm {
            id,
            token,
            mode,
            overwrite,
            target_id,
        } => {
            let point = saved.iter().find(|p| p.id == id);
            let boundary = point
                .and_then(|p| {
                    points
                        .iter()
                        .find(|b| b.session == p.session && b.turn == p.turn)
                })
                .or_else(|| {
                    points
                        .iter()
                        .find(|p| format!("turn:{}:{}", p.session, p.turn) == id)
                });
            let code = !matches!(mode, RewindMode::Conversation);
            let conversation = !matches!(mode, RewindMode::Code);
            if conversation && point.is_some_and(|p| p.protection || p.incomplete) {
                return Err(error("rewind_protection_is_code_only"));
            }
            let prepared = if code {
                Some(store.prepare_restore(&id, &token, overwrite)?)
            } else {
                None
            };
            // Fork first, so a failed materialization never discards code. If
            // the subsequent workspace write fails the original remains intact,
            // and its protection checkpoint is available for explicit recovery.
            let fork = if conversation {
                let b = boundary.ok_or_else(|| error("rewind_boundary_unavailable"))?;
                Some(
                    catalog
                        .fork_before_turn(source, &target_id, &b.session, b.turn, live)
                        .map_err(|e| error(e.code()))?,
                )
            } else {
                None
            };
            let undo = if let Some(prepared) = prepared {
                Some(store.restore_prepared(prepared)?)
            } else {
                None
            };
            Ok(serde_json::json!({"restored":code,"undoId":undo,"fork":fork}))
        }
    }
}

/// Stable control-plane errors; no raw command diagnostics or source content.
pub fn error_code(e: &io::Error) -> &'static str {
    let message = e.to_string();
    for code in [
        "rewind_preview_changed",
        "rewind_invalid_diff_offset",
        "rewind_git_timeout",
        "rewind_git_lifecycle_unavailable",
        "rewind_file_too_large",
        "rewind_symlink_privilege_required",
        "rewind_restore_backup_retained",
        "rewind_invalid_path",
        "rewind_repository_mismatch",
        "rewind_submodule_requires_manual_restore",
        "rewind_external_conflicts",
        "rewind_checkpoint_unavailable",
        "rewind_protection_is_code_only",
        "rewind_boundary_unavailable",
        "rewind_retention_must_be_positive",
        "rewind_parent_changed",
        "rewind_directory_collision",
        "fork_source_busy",
        "fork_source_held",
        "fork_invalid_source",
        "fork_source_unavailable",
        "fork_no_completed_turn",
        "fork_conflicting_operation",
        "fork_history_too_large",
        "fork_storage_unavailable",
        "fork_invalid_cutoff",
        "fork_request_in_progress",
    ] {
        if message.starts_with(code) {
            return code;
        }
    }
    "rewind_storage_unavailable"
}
