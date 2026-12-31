//! Explicit local management commands. Nothing in model text can invoke this UI.
use super::*;
pub(super) fn manage(state: &mut TuiState, command: &str, managed: Option<&ManagedTuiContext>) {
    let locale = state.locale.id();
    let t = |zh: &str, en: &str, hant: &str| -> String {
        match locale {
            "en" => en,
            "zh-Hant" => hant,
            _ => zh,
        }
        .to_owned()
    };
    let root = managed
        .and_then(|m| m.catalog.workspace_dir().parent()?.parent())
        .map(|p| clew::local_data_root::LocalDataRoot::new(p.to_path_buf()))
        .or_else(|| clew::local_data_root::LocalDataRoot::resolve().ok());
    let Some(root) = root else {
        state.notify_local(LocalNotice::UrgentError(
            t(
                "Hooks：应用目录不可用",
                "Hooks: application directory unavailable",
                "Hooks：應用程式目錄無法使用",
            )
            .into(),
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
            state.notify_local(LocalNotice::UrgentError(t("用法：/hooks | /hooks trust <layer> <hash> | /hooks revoke <layer> | /hooks enable|disable <layer>","Usage: /hooks | /hooks trust <layer> <hash> | /hooks revoke <layer> | /hooks enable|disable <layer>","用法：/hooks | /hooks trust <layer> <hash> | /hooks revoke <layer> | /hooks enable|disable <layer>").into()));
            return;
        }
    };
    let sources = match action {
        Some(action) => manager.change(action),
        None => Ok(manager.sources()),
    };
    match sources {
        Err(error) => state.notify_local(LocalNotice::UrgentError(
            format!(
                "Hooks: {error}; {}",
                t(
                    "请重新打开 /hooks 核对当前内容。",
                    "Refresh /hooks and review current content.",
                    "請重新開啟 /hooks 核對目前內容。"
                )
            )
            .into(),
        )),
        Ok(sources) => {
            let mut content = t(
                "Hooks · global / project / local\n已信任脚本以你的本机权限运行；哈希只覆盖配置，不包含引用脚本。\n",
                "Hooks · global / project / local\nTrusted scripts run with your local user permissions. Hash trust covers this configuration, not referenced scripts.\n",
                "Hooks · global / project / local\n已信任腳本以你的本機權限執行；雜湊僅涵蓋配置，不包括引用腳本。\n",
            );
            for source in sources {
                content.push_str(&format!(
                    "\n{} · {} · {}\n{}\nSHA256: {}\n{}\n",
                    source.layer,
                    if source.enabled {
                        t("已启用", "enabled", "已啟用")
                    } else {
                        t("已禁用", "disabled", "已停用")
                    },
                    if !source.exists {
                        t("未配置", "not configured", "未配置")
                    } else if source.trusted {
                        t("已信任", "trusted", "已信任")
                    } else {
                        t(
                            "待确认（REVIEW REQUIRED）",
                            "REVIEW REQUIRED",
                            "待確認（REVIEW REQUIRED）",
                        )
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
                        "{} /hooks trust {} {}\n",
                        t("审阅后确认：", "After reviewing:", "審閱後確認："),
                        source.layer,
                        source.hash
                    ));
                }
            }
            content.push_str(
                "\n/hooks revoke project · /hooks disable global · /hooks enable global\n",
            );
            content.push_str(&t("更改立即在已有会话生效；项目内容变化后需重新确认。", "Changes apply immediately to existing sessions; changed project content requires new trust.", "變更立即在既有會話生效；專案內容變更後需重新確認。"));
            state.notify_local(LocalNotice::Notice(content.into()));
        }
    }
}
