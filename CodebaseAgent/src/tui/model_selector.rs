//! Daily model selection: drafts do not change the working model until Enter accepts a choice.

use super::{InputEditor, theme};
use crate::model_management::{ModelChoice, View};
use codebase_agent::ReasoningPolicy;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::Rect,
    style::Style,
    widgets::{List, ListItem, ListState, Paragraph, Wrap},
};
pub(super) enum Action {
    Continue,
    Close,
    Configure,
    Use(ModelChoice),
    Exit,
}
enum Page {
    Models,
    Thinking {
        choice: ModelChoice,
        options: Vec<ReasoningPolicy>,
        selected: usize,
        label: String,
    },
    Problem {
        choice: ModelChoice,
        message: String,
    },
}
pub(super) struct Selector {
    view: View,
    page: Page,
    selected_id: Option<String>,
    query: InputEditor,
    list: ListState,
    status: String,
}
impl Selector {
    pub fn new(view: View) -> Self {
        let selected_id = view
            .rows
            .iter()
            .find(|row| row.current)
            .or(view.rows.first())
            .map(|row| row.id.clone());
        Self {
            view,
            page: Page::Models,
            selected_id,
            query: InputEditor::default(),
            list: ListState::default(),
            status: String::new(),
        }
    }
    pub fn refresh(&mut self, view: View) {
        self.view = view;
        if !self
            .filtered()
            .iter()
            .any(|row| Some(&row.id) == self.selected_id.as_ref())
        {
            self.selected_id = self.filtered().first().map(|row| row.id.clone());
        }
    }
    fn filtered(&self) -> Vec<&crate::model_management::ModelRow> {
        let query = self.query.text.to_lowercase();
        let mut rows = self
            .view
            .rows
            .iter()
            .filter(|row| {
                row.visible
                    && format!("{} {} {}", row.service_label, row.label, row.identity)
                        .to_lowercase()
                        .contains(&query)
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| {
            (&a.service_label, &a.service_id, &a.id).cmp(&(&b.service_label, &b.service_id, &b.id))
        });
        rows
    }
    pub fn failed(&mut self, choice: ModelChoice, message: String) {
        self.page = Page::Problem { choice, message };
    }
    pub fn key(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
        {
            return Action::Exit;
        }
        if key.code == KeyCode::F(2) {
            return Action::Configure;
        }
        match &mut self.page {
            Page::Thinking {
                choice,
                options,
                selected,
                ..
            } => match key.code {
                KeyCode::Esc => self.page = Page::Models,
                KeyCode::Up | KeyCode::Left => *selected = selected.saturating_sub(1),
                KeyCode::Down | KeyCode::Right => {
                    *selected = (*selected + 1).min(options.len().saturating_sub(1))
                }
                KeyCode::Enter => {
                    choice.reasoning = options[*selected].clone();
                    return Action::Use(choice.clone());
                }
                _ => {}
            },
            Page::Problem { choice, .. } => match key.code {
                KeyCode::Char('n') => {
                    let mut choice = choice.clone();
                    choice.new_thread = true;
                    return Action::Use(choice);
                }
                KeyCode::Enter | KeyCode::Esc => self.page = Page::Models,
                _ => {}
            },
            Page::Models => match key.code {
                KeyCode::Esc | KeyCode::F(4) => {
                    if self.query.text.is_empty() {
                        return Action::Close;
                    }
                    self.query.clear();
                }
                KeyCode::Up | KeyCode::Down => {
                    let rows = self.filtered();
                    let position = rows
                        .iter()
                        .position(|row| Some(&row.id) == self.selected_id.as_ref())
                        .unwrap_or(0);
                    let position = if key.code == KeyCode::Up {
                        position.saturating_sub(1)
                    } else {
                        (position + 1).min(rows.len().saturating_sub(1))
                    };
                    self.selected_id = rows.get(position).map(|row| row.id.clone());
                }
                KeyCode::Enter => {
                    let Some(row) = self
                        .filtered()
                        .into_iter()
                        .find(|row| Some(&row.id) == self.selected_id.as_ref())
                        .cloned()
                    else {
                        self.status = "没有匹配模型；F2配置接入".to_owned();
                        return Action::Continue;
                    };
                    if let Some(error) = row.unavailable {
                        self.status = format!("{error}；F2配置修复");
                        return Action::Continue;
                    }
                    let choice = ModelChoice {
                        profile: row.id.clone(),
                        version: self.view.version.clone(),
                        reasoning: row.working_reasoning.clone(),
                        new_thread: false,
                    };
                    let capability = self.view.capabilities.get(&row.id);
                    if row.reasoning_available {
                        let mut options = vec![
                            ReasoningPolicy::Off,
                            ReasoningPolicy::ServiceDefault,
                            ReasoningPolicy::Enabled { effort: None },
                        ];
                        if let Some(capability) = capability {
                            options.extend(
                                capability
                                    .levels
                                    .iter()
                                    .filter(|level| {
                                        matches!(level.as_str(), "low" | "high" | "max")
                                    })
                                    .map(|level| ReasoningPolicy::Enabled {
                                        effort: Some(level.clone()),
                                    }),
                            );
                        }
                        let selected = options
                            .iter()
                            .position(|policy| *policy == choice.reasoning)
                            .unwrap_or(0);
                        self.page = Page::Thinking {
                            choice,
                            options,
                            selected,
                            label: format!(
                                "{} · {}\n{}",
                                row.service_label,
                                row.identity,
                                capability
                                    .map_or("能力未知".to_owned(), |capability| capability
                                        .summary())
                            ),
                        };
                    } else {
                        return Action::Use(ModelChoice {
                            reasoning: ReasoningPolicy::Off,
                            ..choice
                        });
                    }
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.query.insert(&ch.to_string());
                    self.selected_id = self.filtered().first().map(|row| row.id.clone());
                }
                KeyCode::Backspace => {
                    self.query.edit_key(KeyCode::Backspace, usize::MAX);
                    self.selected_id = self.filtered().first().map(|row| row.id.clone());
                }
                _ => {}
            },
        }
        Action::Continue
    }
    pub fn presentation(&self) -> (&'static str, u16, u16) {
        match &self.page {
            Page::Models => {
                let rows = self.filtered();
                let groups = rows
                    .iter()
                    .map(|row| &row.service_id)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len();
                (
                    "选择工作模型",
                    80,
                    (rows.len() + groups + 11).min(26) as u16,
                )
            }
            Page::Thinking { options, .. } => ("选择思考", 80, (options.len() + 10) as u16),
            Page::Problem { .. } => ("模型选择反馈", 80, 16),
        }
    }
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        match &self.page {
            Page::Models => {
                let header = Rect::new(area.x, area.y, area.width, area.height.min(if area.height >= 7 { 2 } else { 1 }));
                frame.render_widget(Paragraph::new(format!("搜索：{}", if self.query.text.is_empty() { "输入模型或接入名称…" } else { &self.query.text })).style(Style::default().fg(if self.query.text.is_empty() { theme::MUTED } else { theme::TEXT })), header);
                let footer_height = area.height.saturating_sub(header.height).min(if area.height >= 7 { 3 } else { 1 });
                let body = Rect::new(area.x, header.bottom(), area.width, area.height.saturating_sub(header.height + footer_height));
                let rows = self.filtered();
                let mut items = Vec::new();
                let mut group = None;
                let mut selected = None;
                let mut detail = String::new();
                for row in rows {
                    if group.as_ref() != Some(&row.service_id) {
                        let same_name = self.view.rows.iter().any(|other| other.service_label == row.service_label && other.service_id != row.service_id);
                        let title = if same_name { format!("{} [{}]", row.service_label, row.service_id) } else { row.service_label.clone() };
                        items.push(ListItem::new(format!("── {title} ──")).style(Style::default().fg(theme::ACCENT)));
                        group = Some(row.service_id.clone());
                    }
                    if Some(&row.id) == self.selected_id.as_ref() {
                        selected = Some(items.len());
                        detail = row.identity.clone();
                    }
                    items.push(ListItem::new(format!("{} {}{}", if row.current { "✓" } else { " " }, row.label, if row.unavailable.is_some() { " [缺凭据]" } else if row.current { " [当前]" } else { "" })));
                }
                if items.is_empty() { items.push(ListItem::new("没有匹配模型；F2配置接入").style(Style::default().fg(theme::MUTED))); }
                self.list.select(selected);
                frame.render_stateful_widget(List::new(items).highlight_style(Style::default().fg(theme::TEXT).bg(theme::SELECTED)), body, &mut self.list);
                let notice = if self.status.is_empty() { self.view.memory_notice.as_deref().unwrap_or("") } else { &self.status };
                let footer = Rect::new(area.x, body.bottom(), area.width, footer_height);
                let hints = "↑↓选择 · Enter继续 · F2配置 · Esc返回";
                let footer_text = if footer_height >= 3 { format!("{detail}\n{notice}\n{hints}") } else if !notice.is_empty() { notice.to_owned() } else { hints.to_owned() };
                frame.render_widget(Paragraph::new(footer_text).style(Style::default().fg(theme::MUTED)), footer);
            }
            Page::Thinking { label, options, selected, .. } => {
                let header = Rect::new(area.x, area.y, area.width, area.height.saturating_sub(2).min(3));
                frame.render_widget(Paragraph::new(label.as_str()).wrap(Wrap { trim: false }).style(Style::default().fg(theme::MUTED)), header);
                let footer_height = area.height.saturating_sub(header.height).min(1);
                let body = Rect::new(area.x, header.bottom(), area.width, area.height.saturating_sub(header.height + footer_height));
                self.list.select(Some(*selected));
                frame.render_stateful_widget(List::new(options.iter().map(|policy| ListItem::new(format!("  {}", policy_label(policy)))).collect::<Vec<_>>()).highlight_style(Style::default().fg(theme::TEXT).bg(theme::SELECTED)), body, &mut self.list);
                frame.render_widget(Paragraph::new(if area.width >= 50 { "↑↓选择 · Enter使用并回对话 · Esc返回模型" } else { "↑↓选择 · Enter使用 · Esc返回" }).style(Style::default().fg(theme::MUTED)), Rect::new(area.x, body.bottom(), area.width, footer_height));
            }
            Page::Problem { message, .. } => frame.render_widget(Paragraph::new(format!("无法在当前历史中使用，原工作模型保持。\n{message}\n\nEnter/Esc返回选择 · n明确在新对话使用")).wrap(Wrap { trim: false }), area),
        }
    }
}
fn policy_label(policy: &ReasoningPolicy) -> String {
    match policy {
        ReasoningPolicy::Off => "关闭".to_owned(),
        ReasoningPolicy::ServiceDefault => "服务默认（可能开启）".to_owned(),
        ReasoningPolicy::Enabled { effort: None } => "开启 · 模型默认档".to_owned(),
        ReasoningPolicy::Enabled {
            effort: Some(effort),
        } => format!("开启 · {effort}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn view() -> View {
        let path = std::env::temp_dir().join(crate::new_runtime_id("selector-test"));
        std::fs::write(&path, include_str!("../../config.example.json")).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load().unwrap();
        let manager = crate::model_management::ModelManagement::new(store, snapshot);
        let mut view = manager.view();
        for row in &mut view.rows {
            row.unavailable = None;
        }
        std::fs::remove_file(path).unwrap();
        view
    }
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    #[test]
    fn same_named_connections_render_separate_stable_service_groups() {
        let mut view = view();
        for row in &mut view.rows {
            row.service_label = "same-connection".to_owned();
        }
        let mut selector = Selector::new(view);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert_eq!(text.matches("── same-connection").count(), 2);
        assert!(text.contains("[deepseek]") && text.contains("[strata]"));
    }
    #[test]
    fn selection_then_thinking_uses_once_without_confirmation_and_escape_does_not_publish() {
        let mut view = view();
        view.rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap()
            .reasoning_available = true;
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".to_owned());
        assert!(matches!(
            selector.key(key(KeyCode::Enter)),
            Action::Continue
        ));
        assert!(matches!(selector.page, Page::Thinking { .. }));
        selector.key(key(KeyCode::Esc));
        assert!(matches!(selector.page, Page::Models));
        selector.key(key(KeyCode::Enter));
        selector.key(key(KeyCode::Down));
        let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
            panic!("one final Enter directly uses")
        };
        assert_eq!(choice.reasoning, ReasoningPolicy::ServiceDefault);
        assert!(!choice.new_thread);
        assert!(selector.view.rows.iter().all(|row| !row.current));
    }
    #[test]
    fn search_keeps_user_connection_group_and_incompatible_choice_has_explicit_new_thread_route() {
        let mut selector = Selector::new(view());
        for ch in "strata".chars() {
            selector.key(key(KeyCode::Char(ch)));
        }
        assert_eq!(selector.filtered().len(), 2);
        let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
            panic!("unknown thinking skips stage")
        };
        selector.failed(choice, "incompatible history".to_owned());
        let Action::Use(choice) = selector.key(key(KeyCode::Char('n'))) else {
            panic!()
        };
        assert!(choice.new_thread);
    }
}
