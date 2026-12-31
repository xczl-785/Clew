use super::*;
pub(super) fn manage(state: &mut TuiState, command: &str, managed: Option<&ManagedTuiContext>) {
    let root = managed
        .and_then(|m| m.catalog.workspace_dir().parent()?.parent())
        .map(|p| clew::local_data_root::LocalDataRoot::new(p.to_owned()))
        .or_else(|| clew::local_data_root::LocalDataRoot::resolve().ok());
    let Some(root) = root else { return };
    let manager =
        clew::verification::Verification::new(root, &state.repository_root, &state.thread_id);
    if command.trim() == "/verify" {
        state.verification_panel = Some(Panel::new(manager));
        return;
    }
    use clew::verification::VerifyAction;
    let words: Vec<_> = command.split_whitespace().collect();
    let action = match words.as_slice() {
        ["/verify"] => None,
        ["/verify", "on"] => Some(VerifyAction::Session {
            enabled: Some(true),
            review: None,
        }),
        ["/verify", "off"] => Some(VerifyAction::Session {
            enabled: Some(false),
            review: None,
        }),
        ["/verify", "review", v] if *v == "on" || *v == "off" => Some(VerifyAction::Session {
            enabled: None,
            review: Some(*v == "on"),
        }),
        ["/verify", "trust", layer, hash] => Some(VerifyAction::Trust {
            layer: (*layer).into(),
            hash: (*hash).into(),
        }),
        ["/verify", "revoke", layer] => Some(VerifyAction::Revoke {
            layer: (*layer).into(),
        }),
        ["/verify", "adopt", index] => {
            let view = manager.view();
            let selected = index
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| view.suggestions.get(i))
                .cloned();
            let Some(cmd) = selected else {
                state.notify_local(LocalNotice::UrgentError(
                    "/verify adopt <suggestion number> (review the command first)".into(),
                ));
                return;
            };
            let source = &view.sources[0];
            let mut config = view.config;
            config.commands = vec![cmd];
            Some(VerifyAction::Save {
                layer: "global".into(),
                hash: source.hash.clone(),
                content: serde_json::to_string_pretty(&config).unwrap(),
            })
        }
        _ => {
            state.notify_local(LocalNotice::Notice("/verify | /verify on|off | /verify review on|off | /verify trust <layer> <hash> | /verify revoke <layer> | /verify adopt <number>".into()));
            return;
        }
    };
    let result = match action {
        Some(a) => manager.change(a),
        None => Ok(manager.view()),
    };
    match result{Ok(view)=>state.notify_local(LocalNotice::Notice(format!("交付验证 / Delivery verification\n默认关闭；项目命令需哈希信任；现有命令权限不变。\n{}\n/verify on|off · /verify review on|off · /verify trust project <hash> · /verify adopt <number>\nSuggestions are not run until explicitly adopted and enabled; evidence retains command exit and truncation facts.",serde_json::to_string_pretty(&view).unwrap()).into())),Err(e)=>state.notify_local(LocalNotice::UrgentError(format!("Verification: {e}").into()))}
}

pub(super) struct Panel {
    manager: clew::verification::Verification,
    view: clew::verification::VerifyView,
    details: Option<String>,
    pending: Option<clew::verification::VerifyAction>,
    notice: String,
    scroll: u16,
}
impl Panel {
    fn new(manager: clew::verification::Verification) -> Self {
        let view = manager.view();
        Self {
            manager,
            view,
            details: None,
            pending: None,
            notice: String::new(),
            scroll: 0,
        }
    }
    fn apply(&mut self, action: clew::verification::VerifyAction) {
        match self.manager.change(action) {
            Ok(v) => {
                self.view = v;
                self.notice = "Updated / 已更新".into()
            }
            Err(e) => self.notice = e,
        }
    }
    pub fn key(&mut self, key: KeyEvent) -> bool {
        use clew::verification::VerifyAction;
        if self.details.is_some() {
            match key.code {
                KeyCode::Esc => {
                    self.details = None;
                    self.pending = None;
                    self.scroll = 0
                }
                KeyCode::Char('y') if self.pending.is_some() => {
                    let action = self.pending.take().unwrap();
                    self.apply(action);
                    self.details = None;
                    self.scroll = 0
                }
                KeyCode::Down | KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
                KeyCode::Up | KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
                _ => {}
            }
            return false;
        }
        match key.code {
            KeyCode::Esc => return true,
            KeyCode::Char('v') => self.apply(VerifyAction::Session {
                enabled: Some(!self.view.config.enabled),
                review: None,
            }),
            KeyCode::Char('r') => self.apply(VerifyAction::Session {
                enabled: None,
                review: Some(!self.view.config.review),
            }),
            KeyCode::Char('p') => {
                let s = &self.view.sources[1];
                self.details = Some(format!(
                    "{}\nSHA-256: {}\n\n{}\n\nY: trust this reviewed content / 信任已审阅内容 · Esc: cancel",
                    s.path, s.hash, s.content
                ));
                if s.exists && s.problem.is_none() {
                    self.pending = Some(VerifyAction::Trust {
                        layer: "project".into(),
                        hash: s.hash.clone(),
                    })
                }
            }
            KeyCode::Char('u') => self.apply(VerifyAction::Revoke {
                layer: "project".into(),
            }),
            KeyCode::Char('e') => {
                self.details = Some(serde_json::to_string_pretty(&self.view.evidence).unwrap());
                self.scroll = 0
            }
            KeyCode::Char('g') => {
                let s = &self.view.sources[0];
                self.details = Some(format!("{}\n\n{}", s.path, s.content));
                self.scroll = 0
            }
            KeyCode::Char('a') => {
                if let Some(command) = self.view.suggestions.first() {
                    let mut config = self.view.config.clone();
                    config.commands = vec![command.clone()];
                    let content = serde_json::to_string_pretty(&config).unwrap();
                    self.details = Some(format!(
                        "Adopt suggested command / 采纳建议（不会自动启用）\n{}\n\nY: save / 保存 · Esc: cancel",
                        content
                    ));
                    self.pending = Some(VerifyAction::Save {
                        layer: "global".into(),
                        content,
                        hash: self.view.sources[0].hash.clone(),
                    })
                }
            }
            KeyCode::Char('f') => self.view = self.manager.view(),
            _ => {}
        }
        false
    }
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>, _: &LocaleSnapshot) {
        modal::dim(frame);
        let area = modal::area(frame.area(), 96, 30);
        let inner = modal::panel(frame, area, "交付验证 / Delivery verification");
        let body = if let Some(details) = &self.details {
            format!(
                "Esc: back / 返回 · ↑↓: scroll\n{}\n\n{}",
                self.notice, details
            )
        } else {
            let mut text = format!(
                "V  Checks / 检查: {}\nR  Independent review / 独立审查: {} (model requests / 会调用模型)\n\nCommands / 检查命令: {} · retries: {} · review retries: {}\n",
                self.view.config.enabled,
                self.view.config.review,
                self.view.config.commands.len(),
                self.view.config.max_retries,
                self.view.config.review_max_retries
            );
            for c in &self.view.config.commands {
                text.push_str(&format!("  {} ({}s)\n", c.command, c.timeout));
            }
            for s in &self.view.sources {
                text.push_str(&format!(
                    "\n{}: {}{}",
                    s.layer,
                    if !s.exists {
                        "not configured / 未配置"
                    } else if s.trusted {
                        "trusted / 已信任"
                    } else {
                        "review required / 待确认"
                    },
                    s.problem
                        .as_ref()
                        .map(|p| format!(" · {p}"))
                        .unwrap_or_default()
                ));
            }
            if let Some(e) = self.view.evidence.first() {
                text.push_str(&format!(
                    "\n\nLatest / 最近: turn {} attempt {} · passed {}",
                    e["turn"], e["attempt"], e["passed"]
                ));
            }
            text.push_str("\n\nP review/trust project / 审阅信任项目 · U revoke / 撤销\nG global config / 全局配置 · A adopt suggestion / 采纳建议\nE expand evidence / 展开证据 · F refresh / 刷新 · Esc close\n\nDefault off; no changes means no commands or model calls.\n默认关闭；无净改动不调用检查或审查；失败保留代码。\n");
            text.push_str(&self.notice);
            text
        };
        frame.render_widget(
            ratatui::widgets::Paragraph::new(body)
                .wrap(ratatui::widgets::Wrap { trim: false })
                .scroll((self.scroll, 0)),
            inner,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_toggle_review_confirm_and_fold_evidence() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let repo = d.path().join("repo");
        std::fs::create_dir_all(repo.join(".clew")).unwrap();
        std::fs::write(
            repo.join(".clew/verify.json"),
            r#"{"enabled":true,"commands":[{"command":"echo check"}]}"#,
        )
        .unwrap();
        let manager = clew::verification::Verification::new(
            clew::local_data_root::LocalDataRoot::new(home),
            repo,
            "t",
        );
        let mut panel = Panel::new(manager);
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        assert!(!panel.view.config.enabled);
        panel.key(key('p'));
        assert!(panel.pending.is_some());
        assert!(!panel.view.sources[1].trusted);
        panel.key(key('y'));
        assert!(panel.view.sources[1].trusted);
        assert!(panel.view.config.enabled);
        panel.key(key('v'));
        assert!(!panel.view.config.enabled);
        panel.key(key('e'));
        assert!(panel.details.is_some());
        panel.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(panel.details.is_none());
        assert!(panel.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    }
}
