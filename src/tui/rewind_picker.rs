//! Local user-owned restoration; never exposed as an autonomous model tool.
use super::*;
use clew::rewind::service::{RewindCommand, RewindMode};
use ratatui::{Frame, widgets::Paragraph};
use serde_json::Value;
pub(super) struct Panel {
    catalog: ConversationCatalog,
    source: String,
    live: Option<clew::ThreadReadHandle>,
    points: Vec<Value>,
    selected: usize,
    preview: Option<Value>,
    mode: usize,
    overwrite: bool,
    scroll: u16,
    notice: String,
    target: String,
}
impl Panel {
    pub fn new(
        catalog: ConversationCatalog,
        source: String,
        live: Option<clew::ThreadReadHandle>,
    ) -> Result<Self, String> {
        let view =
            clew::rewind::service::handle(&catalog, &source, live.as_ref(), RewindCommand::List)
                .map_err(|e| e.to_string())?;
        Ok(Self {
            catalog,
            source,
            live,
            points: view["points"].as_array().cloned().unwrap_or_default(),
            selected: 0,
            preview: None,
            mode: 0,
            overwrite: false,
            scroll: 0,
            notice: view["coverage"].as_str().unwrap_or("").into(),
            target: crate::new_runtime_id("fork"),
        })
    }
    pub fn key(&mut self, key: KeyEvent) -> Option<UiAction> {
        if key.code == KeyCode::Esc {
            return None;
        }
        let result: Result<Option<PathBuf>, String> = (|| {
            match key.code {
                KeyCode::Up if self.preview.is_none() => {
                    self.selected = self.selected.saturating_sub(1)
                }
                KeyCode::Down if self.preview.is_none() => {
                    self.selected = (self.selected + 1).min(self.points.len().saturating_sub(1))
                }
                KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
                KeyCode::PageDown => self.scroll = self.scroll.saturating_add(10),
                KeyCode::Tab => {
                    self.mode = (self.mode + 1) % 3;
                    self.overwrite = false;
                }
                KeyCode::Char('o') if self.preview.is_some() => self.overwrite = !self.overwrite,
                KeyCode::Char('n') if self.preview.is_some() => {
                    let old = self.preview.as_ref().unwrap();
                    if let Some(offset) = old["nextDiffOffset"].as_u64() {
                        let id = old["id"].as_str().unwrap_or("").to_owned();
                        let mut next = clew::rewind::service::handle(
                            &self.catalog,
                            &self.source,
                            self.live.as_ref(),
                            RewindCommand::Preview {
                                id,
                                diff_offset: offset as usize,
                            },
                        )
                        .map_err(|e| e.to_string())?;
                        if next["token"] != old["token"] {
                            self.preview = None;
                            return Err("文件已变化，请重新预览".into());
                        }
                        next["diff"] = Value::String(format!(
                            "{}{}",
                            old["diff"].as_str().unwrap_or(""),
                            next["diff"].as_str().unwrap_or("")
                        ));
                        self.preview = Some(next);
                    }
                }
                KeyCode::Backspace => {
                    self.preview = None;
                    self.overwrite = false;
                    self.scroll = 0;
                }
                KeyCode::Enter => {
                    let Some(point) = self.points.get(self.selected) else {
                        return Ok(None);
                    };
                    let id = point["id"].as_str().unwrap_or("").to_owned();
                    if let Some(preview) = &self.preview {
                        let result = clew::rewind::service::handle(
                            &self.catalog,
                            &self.source,
                            self.live.as_ref(),
                            RewindCommand::Confirm {
                                id,
                                token: preview["token"].as_str().unwrap_or("").into(),
                                mode: match self.mode {
                                    1 => RewindMode::CodeAndConversation,
                                    2 => RewindMode::Conversation,
                                    _ => RewindMode::Code,
                                },
                                overwrite: self.overwrite,
                                target_id: self.target.clone(),
                            },
                        )
                        .map_err(|e| e.to_string())?;
                        if let Some(id) = result["fork"]["threadId"].as_str() {
                            return Ok(Some(
                                self.catalog.workspace_dir().join(format!("{id}.jsonl")),
                            ));
                        }
                        self.notice =
                            "工作区已恢复，对话保留。可重新打开 /rewind 选择保护快照撤回。".into();
                        self.preview = None;
                        self.points = clew::rewind::service::handle(
                            &self.catalog,
                            &self.source,
                            self.live.as_ref(),
                            RewindCommand::List,
                        )
                        .map_err(|e| e.to_string())?["points"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                    } else {
                        self.preview = Some(
                            clew::rewind::service::handle(
                                &self.catalog,
                                &self.source,
                                self.live.as_ref(),
                                RewindCommand::Preview { id, diff_offset: 0 },
                            )
                            .map_err(|e| e.to_string())?,
                        );
                        if self
                            .preview
                            .as_ref()
                            .is_some_and(|p| p["coverage"] == "conversation_only")
                        {
                            self.mode = 2;
                        }
                        self.scroll = 0;
                    }
                }
                _ => {}
            }
            Ok(None)
        })();
        match result {
            Ok(Some(path)) => Some(UiAction::SwitchConversation(path)),
            Ok(None) => Some(UiAction::Continue),
            Err(e) => {
                self.notice = e;
                Some(UiAction::Continue)
            }
        }
    }
    pub fn draw(&mut self, frame: &mut Frame, _locale: &LocaleSnapshot) {
        modal::dim(frame);
        let area = modal::panel(frame, frame.area(), "回合撤销 / Rewind");
        let mut text = format!(
            "Tab 模式：{}\nEnter 预览 / 确认；Esc 取消；Backspace 重选；PgUp/PgDn 滚动；n 续读大差异\n{}\n\n",
            [
                "仅恢复代码（保留对话）",
                "恢复代码并分叉到轮前",
                "仅分叉对话（代码不动）"
            ][self.mode],
            self.notice
        );
        if self.mode == 1 {
            text.push_str(&format!(
                "\n保护快照留在原会话 {}；需撤回代码时回到原会话 /rewind。\n",
                self.source
            ));
        }
        if let Some(p) = &self.preview {
            text.push_str(&preview_text(p, self.overwrite));
        } else {
            for (i, p) in self.points.iter().enumerate() {
                text.push_str(&format!(
                    "{} {} · {}\n",
                    if i == self.selected { "▶" } else { " " },
                    p["label"].as_str().unwrap_or("turn"),
                    p["files"]
                        .as_u64()
                        .map(|n| format!("{n} 个文件"))
                        .unwrap_or_else(|| "仅对话".into())
                ));
            }
            if self.points.is_empty() {
                text.push_str("没有可撤销的已结束回合。\n");
            }
        }
        let lines = wrap_conversation(&text, area.width)
            .into_iter()
            .map(Line::from)
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines).scroll((self.scroll, 0)), area);
    }
}
fn preview_text(preview: &Value, overwrite: bool) -> String {
    let conversation_only = preview["coverage"] == "conversation_only";
    let files = if conversation_only {
        "仅对话（无代码快照）".into()
    } else {
        let rows = preview["files"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|file| {
                let kind = match file["kind"].as_str().unwrap_or("") {
                    "add" => "新增",
                    "restore" => "恢复",
                    "delete" => "删除",
                    "modify" => "修改",
                    _ => "变更",
                };
                format!("  {kind}：{}", file["path"].as_str().unwrap_or("未知文件"))
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            "无".into()
        } else {
            format!("\n{}", rows.join("\n"))
        }
    };
    let conflicts = preview["conflicts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let conflicts = if conflicts.is_empty() {
        "无".into()
    } else {
        conflicts.join("、")
    };
    format!(
        "受影响文件：{files}\n外部冲突：{conflicts}\n按 o 显式选择覆盖冲突：{}\n\n{}",
        if overwrite { "是" } else { "否" },
        preview["diff"].as_str().unwrap_or("")
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rewind_preview_is_readable_for_files_conflicts_and_conversation_only() {
        let preview = serde_json::json!({"files":[{"kind":"modify","path":"a.txt"},{"kind":"add","path":"新增.txt"}],"conflicts":[],"diff":"@@ diff"});
        let text = preview_text(&preview, false);
        assert!(text.contains("修改：a.txt"));
        assert!(text.contains("新增：新增.txt"));
        assert!(text.contains("外部冲突：无"));
        assert!(!text.contains("[{"));
        let text = preview_text(
            &serde_json::json!({"files":[],"conflicts":["a.txt","b.txt"]}),
            true,
        );
        assert!(text.contains("外部冲突：a.txt、b.txt"));
        assert!(text.contains("覆盖冲突：是"));
        let text = preview_text(
            &serde_json::json!({"coverage":"conversation_only","files":null}),
            false,
        );
        assert!(text.contains("仅对话"));
        assert!(!text.contains("null"));
    }
}
pub(super) fn open(
    state: &mut TuiState,
    managed: Option<&ManagedTuiContext>,
    live: Option<&clew::ThreadReadHandle>,
) {
    if state.running {
        state.notify_local(LocalNotice::UrgentError(
            "运行结束或停止后才能撤销工作区。".into(),
        ));
        return;
    }
    let Some(managed) = managed else {
        return;
    };
    match Panel::new(
        managed.catalog.clone(),
        state.thread_id.clone(),
        live.cloned(),
    ) {
        Ok(panel) => {
            state.reset_selection_for_view();
            state.rewind_panel = Some(panel);
        }
        Err(e) => state.notify_local(LocalNotice::UrgentError(e.into())),
    }
}
