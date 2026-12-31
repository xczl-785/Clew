//! User-driven view/merge/cleanup of marked checkouts; all Git work is shared
//! with Desktop and the parent tool rather than reimplemented by the UI.
use super::*;
use clew::{local_data_root::LocalDataRoot, worktrees::ManagedWorktree};
use ratatui::widgets::{Paragraph, Wrap};

pub(super) struct Panel {
    root: LocalDataRoot,
    source: PathBuf,
    records: Vec<ManagedWorktree>,
    selected: usize,
    preview: Option<String>,
    confirm: Option<bool>,
    discard_ignored: bool,
    notice: String,
    scroll: u16,
}
impl Panel {
    fn new(root: LocalDataRoot, repo: &std::path::Path) -> Result<Self, String> {
        let current = ManagedWorktree::for_path(repo)?;
        let source = current.map_or_else(|| repo.to_owned(), |w| w.source);
        let records = ManagedWorktree::list(&root, &source)?;
        Ok(Self {
            root,
            source,
            records,
            selected: 0,
            preview: None,
            confirm: None,
            discard_ignored: false,
            notice: String::new(),
            scroll: 0,
        })
    }
    fn refresh(&mut self) -> Result<(), String> {
        self.records = ManagedWorktree::list(&self.root, &self.source)?;
        self.selected = self.selected.min(self.records.len().saturating_sub(1));
        Ok(())
    }
    fn run(&mut self, key: KeyEvent) -> Result<bool, String> {
        if let Some(merge) = self.confirm {
            match key.code {
                KeyCode::Esc | KeyCode::Char('n') => self.confirm = None,
                KeyCode::Char('y') => {
                    self.confirm = None;
                    let record = self
                        .records
                        .get_mut(self.selected)
                        .ok_or("No worktree selected")?;
                    self.notice = if merge {
                        let result = record.merge(&self.source)?;
                        if result.merged {
                            format!(
                                "Merged · 已合入。{}",
                                result.cleanup_error.unwrap_or_else(|| {
                                    "Checkout and branch cleaned · 已清理".into()
                                })
                            )
                        } else {
                            format!(
                                "Conflict · 冲突；双方均保留：{}",
                                result.conflicts.join(", ")
                            )
                        }
                    } else {
                        record.cleanup_with_ignored(self.discard_ignored)?;
                        "Cleaned · 已清理；历史保留".into()
                    };
                    self.preview = None;
                    self.refresh()?;
                }
                _ => {}
            }
            return Ok(false);
        }
        match key.code {
            KeyCode::Esc => {
                if self.preview.take().is_none() {
                    return Ok(true);
                }
                self.scroll = 0;
            }
            KeyCode::Up if self.preview.is_none() => {
                self.selected = self.selected.saturating_sub(1)
            }
            KeyCode::Down if self.preview.is_none() => {
                self.selected = (self.selected + 1).min(self.records.len().saturating_sub(1))
            }
            KeyCode::Up | KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::Down | KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
            KeyCode::Char('r') => self.refresh()?,
            KeyCode::Enter | KeyCode::Char('d') => {
                let record = self
                    .records
                    .get(self.selected)
                    .ok_or("No worktree selected")?;
                let view = record.view()?;
                self.preview = Some(format!(
                    "{}\n{}\n{}",
                    view.worktree.branch,
                    view.summary,
                    format!(
                        "{}\n忽略文件：\n{}",
                        view.diff,
                        view.ignored_files.join("\n")
                    )
                ));
                self.scroll = 0;
            }
            KeyCode::Char('m') | KeyCode::Char('c') | KeyCode::Char('x') => {
                let record = self
                    .records
                    .get(self.selected)
                    .ok_or("No worktree selected")?;
                let view = record.view()?;
                self.preview = Some(format!(
                    "{}\n{}\n{}",
                    view.worktree.branch,
                    view.summary,
                    format!(
                        "{}\n忽略文件：\n{}",
                        view.diff,
                        view.ignored_files.join("\n")
                    )
                ));
                self.discard_ignored = key.code == KeyCode::Char('x');
                self.confirm = Some(key.code == KeyCode::Char('m'));
                self.scroll = 0;
            }
            _ => {}
        }
        Ok(false)
    }
    pub fn key(&mut self, key: KeyEvent) -> bool {
        match self.run(key) {
            Ok(close) => close,
            Err(error) => {
                self.notice = error;
                false
            }
        }
    }
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>, _locale: &LocaleSnapshot) {
        modal::dim(frame);
        let area = modal::area(frame.area(), 110, 35);
        let inner = modal::panel(frame, area, "Worktrees · 隔离工作区 /worktrees");
        let help = if let Some(merge) = self.confirm {
            if merge {
                "确认合入到原工作区？y 确认 / n 取消 · Merge into source?"
            } else {
                if self.discard_ignored {
                    "确认删除以上所有忽略文件并清理？y 确认 / n 取消"
                } else {
                    "确认清理无改动工作区与构建缓存？y 确认 / n 取消"
                }
            }
        } else {
            "↑↓ 选择 · Enter/d diff · m 合入/merge · c 安全清理 · x 含忽略文件清理 · r 刷新 · Esc 返回"
        };
        let mut lines = vec![
            help.into(),
            self.source.display().to_string(),
            self.notice.clone(),
            String::new(),
        ];
        if let Some(preview) = &self.preview {
            lines.push(preview.clone());
        } else {
            for (index, record) in self.records.iter().enumerate() {
                lines.push(format!(
                    "{} {} [{}]\n  {}",
                    if index == self.selected { ">" } else { " " },
                    record.branch,
                    record.state,
                    record.path.display()
                ));
            }
        }
        if self.records.is_empty() {
            lines.push(
                "暂无受管工作区。clew --worktree 或 spawn_agent isolation=worktree 创建。".into(),
            );
        }
        frame.render_widget(
            Paragraph::new(lines.join("\n"))
                .wrap(Wrap { trim: false })
                .scroll((self.scroll, 0)),
            inner,
        );
    }
}
impl TuiState {
    pub(super) fn open_worktrees(&mut self, managed: Option<&ManagedTuiContext>) {
        let result = (|| {
            let context = managed.ok_or("Managed session required")?;
            let root = context
                .catalog
                .workspace_dir()
                .parent()
                .and_then(std::path::Path::parent)
                .ok_or("Application directory unavailable")?;
            Panel::new(
                LocalDataRoot::new(root),
                context.catalog.repository().root(),
            )
        })();
        match result {
            Ok(panel) => self.worktree_panel = Some(panel),
            Err(error) => self.notify_local(LocalNotice::UrgentError(Text::from(error))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worktree_panel_preview_cancel_merge_cleanup_and_render() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&repo)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        git(&["init"]);
        git(&["config", "user.name", "test"]);
        git(&["config", "user.email", "test@localhost"]);
        std::fs::write(repo.join("a"), "old\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "fixture"]);
        let root = LocalDataRoot::new(temp.path().join("state"));
        let worktree = ManagedWorktree::create(&root, &repo, "test").unwrap();
        std::fs::write(worktree.path.join("a"), "new\n").unwrap();
        let mut panel = Panel::new(root, &repo).unwrap();
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        panel.key(key('m'));
        assert_eq!(panel.confirm, Some(true));
        assert_eq!(std::fs::read(repo.join("a")).unwrap(), b"old\n");
        panel.key(key('n'));
        assert!(panel.confirm.is_none());
        panel.key(key('m'));
        panel.key(key('y'));
        assert_eq!(std::fs::read(repo.join("a")).unwrap(), b"new\n");
        assert!(!worktree.path.exists());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        terminal
            .draw(|frame| panel.draw(frame, &LocaleSnapshot::new("en").unwrap()))
            .unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(screen.contains("Worktrees"));
        assert!(screen.contains("clew/wt-"));
    }
}
