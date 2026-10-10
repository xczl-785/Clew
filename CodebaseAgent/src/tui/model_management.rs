//! Model-management drafts and navigation. All side effects are application commands.

use super::{InputEditor, theme};
use crate::app_config::{Authentication, ProfileSettings, ServiceBackend, ServiceSettings};
use crate::model_management::{Command, Effect, ModelEdit, View};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};
use serde_json::json;

pub(super) enum Action {
    Continue,
    Close,
    Exit,
    Use(String, crate::config_store::ConfigVersion),
    Select(crate::model_management::ModelChoice),
    Command(Command),
}

enum Confirmation {
    Use {
        id: String,
        version: crate::config_store::ConfigVersion,
        details: String,
    },
    Remove(String),
    Restore,
    Empty,
    SaveShared,
    ReloadDraft,
    Discard,
    Exit,
}
enum Page {
    List,
    Form(Box<ModelForm>),
    Config,
}

pub(super) struct ManagementState {
    pub view: View,
    selector: Option<super::model_selector::Selector>,
    configuration: Option<super::provider_configuration::Configuration>,
    selector_return: Option<super::model_selector::Selector>,
    profile_service: Option<String>,
    pending_command: Option<Command>,
    page: Page,
    selected: usize,
    status: String,
    confirmation: Option<Confirmation>,
    list_state: ListState,
    detail_scroll: u16,
    rebase_on_reload: bool,
    help: bool,
    confirmation_scroll: u16,
    close_pending: bool,
}

const LABELS: &[&str] = &[
    "模型显示名称",
    "远端模型 ID",
    "协议（←→；Responses思考仍关闭）",
    "实际上下文窗口 tokens（必填）",
    "服务（←→选择已有或新增）",
    "服务显示名称",
    "API 根地址",
    "认证来源（←→选择）",
    "环境变量名（环境来源）",
    "本机密钥（遮蔽；旧密钥留空保留）",
    "最大输出 tokens",
    "输出预留 tokens（留空=最大输出）",
    "压缩阈值 tokens（留空=输入容量80%）",
    "连接超时秒",
    "读取超时秒",
    "等待提示秒",
    "请求期限秒",
    "服务关闭思考参数（←→；只发所选参数）",
    "接入方式（←→选择 custom / SDK）",
    "思考模式（←→；展示与启用独立）",
    "思考档位（←→；只列实际支持）",
    "自定义Chat方言声明（←→；高级）",
    "自定义effort声明（逗号分隔low/high/max）",
    "思考能力来源（只读；F7明确刷新）",
];
const PROTOCOLS: &[&str] = &["chat_completions", "responses"];
const AUTHS: &[&str] = &["无认证", "环境变量 Bearer", "本机受保护密钥"];
const EXTRAS: &[&str] = &[
    "不添加厂商参数",
    "thinking.type=disabled",
    "reasoning_effort=none",
];

struct ModelForm {
    expected_version: crate::config_store::ConfigVersion,
    fields: Vec<InputEditor>,
    focus: usize,
    original: Vec<String>,
    profile_id: Option<String>,
    service_id: Option<String>,
    services: Vec<String>,
    service_index: usize,
    protocol: usize,
    backend: usize,
    reasoning_mode: usize,
    reasoning_effort: Option<String>,
    custom_dialect: usize,
    auth: usize,
    extra: usize,
    keep_reference: Option<String>,
    affected: Vec<String>,
    original_service: Option<ServiceSettings>,
    original_profile_display: Option<String>,
    allowed_efforts: Vec<String>,
    original_extra: usize,
    service_baseline: Vec<String>,
    advanced: bool,
    profile_only: bool,
}

impl ManagementState {
    pub fn new(view: View) -> Self {
        let selected = view.rows.iter().position(|row| row.current).unwrap_or(0);
        let status = if view.file_error.is_some() {
            "配置文件无效；c配置入口可修复、恢复或明确新建".to_owned()
        } else if view.rows.is_empty() {
            "尚无模型；a添加。保存、使用和设默认是独立动作".to_owned()
        } else {
            "保存不切换当前模型；Enter使用，s仅设下次启动默认".to_owned()
        };
        Self {
            view,
            selector: None,
            configuration: None,
            selector_return: None,
            profile_service: None,
            pending_command: None,
            page: Page::List,
            selected,
            status,
            confirmation: None,
            list_state: ListState::default(),
            detail_scroll: 0,
            rebase_on_reload: false,
            help: false,
            confirmation_scroll: 0,
            close_pending: false,
        }
    }

    pub fn configuration(view: View) -> Self {
        let mut state = Self::new(view.clone());
        state.configuration = Some(super::provider_configuration::Configuration::new(view));
        state
    }
    fn return_selection(&mut self) {
        self.configuration = None;
        self.page = Page::List;
        self.selector = Some(
            self.selector_return
                .take()
                .unwrap_or_else(|| super::model_selector::Selector::new(self.view.clone())),
        );
        if let Some(selector) = &mut self.selector {
            selector.refresh(self.view.clone());
        }
    }
    pub fn take_command(&mut self) -> Option<Command> {
        self.pending_command.take()
    }
    pub fn take_close(&mut self) -> bool {
        std::mem::take(&mut self.close_pending)
    }
    pub fn selection(view: View) -> Self {
        let mut state = Self::new(view.clone());
        state.selector = Some(super::model_selector::Selector::new(view));
        state
    }
    pub fn selection_failed(
        &mut self,
        choice: crate::model_management::ModelChoice,
        message: String,
    ) {
        if let Some(selector) = &mut self.selector {
            selector.failed(choice, message);
        }
    }
    pub fn receive(&mut self, view: View, result: Result<Effect, String>) {
        self.view = view;
        if let Some(selector) = &mut self.selector {
            selector.receive(self.view.clone(), &result);
            return;
        }
        if let Some(configuration) = &mut self.configuration {
            if matches!(self.page, Page::Form(_)) {
                if matches!(&result, Ok(Effect::Saved)) {
                    if let Some(service) = self.profile_service.take() {
                        configuration.profile_saved(self.view.clone(), service);
                    }
                    self.page = Page::List;
                    self.status = "模型已保存；回目录继续选择，f完成".to_owned();
                } else if let Err(error) = &result {
                    self.status = error.clone();
                }
                return;
            }
            if !matches!(self.page, Page::Config) {
                self.pending_command = configuration.receive(self.view.clone(), &result);
                if configuration.finished(&result) {
                    self.close_pending = true;
                }
                return;
            }
        }
        self.selected = self.selected.min(self.view.rows.len().saturating_sub(1));
        match result {
            Ok(Effect::Opened) => {
                self.status = self
                    .view
                    .testing
                    .clone()
                    .unwrap_or_else(|| "已打开文件；保存后r（表单Ctrl+R）重新加载".to_owned())
            }
            Ok(Effect::Reloaded) if self.rebase_on_reload => {
                if let Page::Form(form) = &mut self.page {
                    match form.rebase(&self.view) {
                        Ok(()) => {
                            self.status =
                                "最新文件已加载，保留修改字段；未改字段采用最新值，请复核后Ctrl+S"
                                    .to_owned()
                        }
                        Err(error) => self.status = error,
                    }
                }
            }
            Ok(_) => {
                self.page = Page::List;
                self.status = "已保存/加载；当前实例保持原设置，使用与设默认单独选择".to_owned();
            }
            Err(error) => self.status = error,
        }
        self.rebase_on_reload = false;
    }

    pub fn refresh(&mut self, view: View) {
        if let Some(selector) = &mut self.selector {
            selector.refresh(view.clone());
        }
        if let Some(configuration) = &mut self.configuration {
            configuration.refresh(view.clone());
        }
        let selected_id = self.view.rows.get(self.selected).map(|row| row.id.clone());
        self.view = view;
        if let Page::Form(form) = &mut self.page {
            form.refresh_choices(&self.view);
        }
        self.selected = selected_id
            .and_then(|id| self.view.rows.iter().position(|row| row.id == id))
            .unwrap_or_else(|| self.selected.min(self.view.rows.len().saturating_sub(1)));
    }

    pub fn search_focused(&self) -> bool {
        self.selector
            .as_ref()
            .is_some_and(super::model_selector::Selector::search_focused)
            || self
                .configuration
                .as_ref()
                .is_some_and(super::provider_configuration::Configuration::search_focused)
    }

    pub fn handle_mouse(&mut self, mouse: crossterm::event::MouseEvent) -> Action {
        if let Some(configuration) = &mut self.configuration {
            return match configuration.mouse(mouse) {
                super::service_configuration::Action::Command(command) => Action::Command(command),
                super::service_configuration::Action::Done => Action::Close,
                _ => Action::Continue,
            };
        }
        match self.selector.as_mut().map(|selector| selector.mouse(mouse)) {
            Some(super::model_selector::Action::Use(choice)) => Action::Select(choice),
            Some(super::model_selector::Action::Command(command)) => Action::Command(command),
            _ => Action::Continue,
        }
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(selector) = &mut self.selector {
            selector.paste(text);
            return;
        }
        if let Some(configuration) = &mut self.configuration
            && !matches!(self.page, Page::Form(_))
        {
            configuration.paste(text);
            return;
        }
        let clean = text.replace(['\r', '\n'], "");
        match &mut self.page {
            Page::Form(form) if !form.is_choice() => form.fields[form.focus].insert(&clean),
            _ => {}
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        if let Some(selector) = &mut self.selector {
            return match selector.key(key) {
                super::model_selector::Action::Continue => Action::Continue,
                super::model_selector::Action::Close => Action::Close,
                super::model_selector::Action::Exit => Action::Exit,
                super::model_selector::Action::Use(choice) => Action::Select(choice),
                super::model_selector::Action::Command(command) => Action::Command(command),
                super::model_selector::Action::Configure => {
                    self.selector_return = self.selector.take();
                    self.configuration = Some(super::provider_configuration::Configuration::new(
                        self.view.clone(),
                    ));
                    self.page = Page::List;
                    Action::Continue
                }
            };
        }
        if self.configuration.is_some() && matches!(self.page, Page::List) {
            let action = self.configuration.as_mut().unwrap().key(key);
            return match action {
                super::service_configuration::Action::Continue => Action::Continue,
                super::service_configuration::Action::Done => {
                    self.return_selection();
                    Action::Continue
                }
                super::service_configuration::Action::Exit => Action::Exit,
                super::service_configuration::Action::Files => {
                    self.page = Page::Config;
                    Action::Continue
                }
                super::service_configuration::Action::Command(command) => Action::Command(command),
                super::service_configuration::Action::Profile {
                    service,
                    model,
                    profile,
                } => {
                    match ModelForm::catalog(&self.view, &service, &model, profile) {
                        Ok(form) => {
                            self.profile_service = Some(service);
                            self.page = Page::Form(Box::new(form));
                            self.status = format!(
                                "补全参数：{}；{}。Ctrl+S保存，Esc返回",
                                model.context_source, model.output_source
                            );
                        }
                        Err(error) => self.status = error,
                    }
                    Action::Continue
                }
            };
        }
        if key.code == KeyCode::Esc && self.view.testing.is_some() {
            return Action::Command(Command::CancelActivity);
        }
        if self.confirmation.is_none() {
            self.confirmation_scroll = 0;
        }
        if key.code == KeyCode::F(1) {
            self.help = !self.help;
            self.detail_scroll = 0;
            return Action::Continue;
        }
        if self.help {
            match key.code {
                KeyCode::Esc => self.help = false,
                KeyCode::Down | KeyCode::PageDown => {
                    self.detail_scroll = self.detail_scroll.saturating_add(1)
                }
                KeyCode::Up | KeyCode::PageUp => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1)
                }
                _ => {}
            }
            return Action::Continue;
        }
        if let Some(confirmation) = self.confirmation.take() {
            if matches!(
                key.code,
                KeyCode::PageDown | KeyCode::Down | KeyCode::PageUp | KeyCode::Up
            ) {
                self.confirmation_scroll = if matches!(key.code, KeyCode::PageDown | KeyCode::Down)
                {
                    self.confirmation_scroll.saturating_add(1)
                } else {
                    self.confirmation_scroll.saturating_sub(1)
                };
                self.confirmation = Some(confirmation);
                return Action::Continue;
            }
            if matches!(key.code, KeyCode::Enter | KeyCode::Char('y')) {
                return match confirmation {
                    Confirmation::Use { id, version, .. } => Action::Use(id, version),
                    Confirmation::Remove(id) => Action::Command(Command::RemoveModel {
                        id,
                        stop_current: true,
                        clear_default: true,
                    }),
                    Confirmation::Restore => Action::Command(Command::Restore),
                    Confirmation::Empty => Action::Command(Command::CreateEmpty),
                    Confirmation::Discard => {
                        self.page = Page::List;
                        Action::Continue
                    }
                    Confirmation::Exit => Action::Exit,
                    Confirmation::SaveShared => self.save_form(true),
                    Confirmation::ReloadDraft => {
                        self.rebase_on_reload = true;
                        Action::Command(Command::Reload)
                    }
                };
            }
            if !matches!(key.code, KeyCode::Esc | KeyCode::Char('n')) {
                self.confirmation = Some(confirmation);
            }
            return Action::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
        {
            if self.dirty() {
                self.confirmation = Some(Confirmation::Exit);
                return Action::Continue;
            }
            return Action::Exit;
        }
        if matches!(self.page, Page::Form(_)) {
            if key.code == KeyCode::F(7) {
                if let Page::Form(form) = &self.page {
                    if let Some(id) = &form.profile_id {
                        return Action::Command(Command::RefreshCapabilities(id.clone()));
                    }
                    self.status = "先保存模型，以保存的接入/端点/模型/凭据明确获取能力".to_owned();
                }
                return Action::Continue;
            }
            if key.code == KeyCode::Esc {
                if self.dirty() {
                    self.confirmation = Some(Confirmation::Discard);
                } else {
                    self.page = Page::List;
                }
                return Action::Continue;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
                return self.save_form(false);
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('r') {
                self.confirmation = Some(Confirmation::ReloadDraft);
                return Action::Continue;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('o') {
                return Action::Command(Command::OpenConfig);
            }
            if let Page::Form(form) = &mut self.page {
                form.handle_key(key, &self.view);
            }
            return Action::Continue;
        }
        if matches!(self.page, Page::Config) {
            match key.code {
                KeyCode::Esc | KeyCode::Char('c') => self.page = Page::List,
                KeyCode::Char('o') => return Action::Command(Command::OpenConfig),
                KeyCode::Char('r') => return Action::Command(Command::Reload),
                KeyCode::Char('b') => self.confirmation = Some(Confirmation::Restore),
                KeyCode::Char('n') => self.confirmation = Some(Confirmation::Empty),
                KeyCode::PageDown | KeyCode::Down => {
                    self.detail_scroll = self.detail_scroll.saturating_add(1)
                }
                KeyCode::PageUp | KeyCode::Up => {
                    self.detail_scroll = self.detail_scroll.saturating_sub(1)
                }
                _ => {}
            }
            return Action::Continue;
        }
        match key.code {
            KeyCode::Esc | KeyCode::F(4) => return Action::Close,
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.detail_scroll = 0;
            }
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(self.view.rows.len().saturating_sub(1));
                self.detail_scroll = 0;
            }
            KeyCode::PageUp => self.detail_scroll = self.detail_scroll.saturating_sub(1),
            KeyCode::PageDown => self.detail_scroll = self.detail_scroll.saturating_add(1),
            KeyCode::Char('c') => {
                self.page = Page::Config;
                self.detail_scroll = 0;
            }
            KeyCode::Char('r') => return Action::Command(Command::Reload),
            KeyCode::Char('m') => {
                if let Some(row) = self.view.rows.get(self.selected) {
                    return Action::Command(Command::RefreshCapabilities(row.id.clone()));
                }
            }
            KeyCode::Char('t') | KeyCode::Char('g') => {
                if let Some(row) = self.view.rows.get(self.selected) {
                    return Action::Command(Command::StartProbe {
                        profile: row.id.clone(),
                        kind: if key.code == KeyCode::Char('t') {
                            crate::model_probe::ProbeKind::Text
                        } else {
                            crate::model_probe::ProbeKind::Tools
                        },
                    });
                }
            }
            KeyCode::Char('a') => self.open_form(None),
            KeyCode::Char('e') => {
                if let Some(row) = self.view.rows.get(self.selected) {
                    self.open_form(Some(row.id.clone()));
                }
            }
            KeyCode::Char('s') => {
                if let Some(row) = self.view.rows.get(self.selected) {
                    return Action::Command(Command::SetDefault(row.id.clone()));
                }
            }
            KeyCode::Char('d') => {
                if let Some(row) = self.view.rows.get(self.selected) {
                    self.confirmation = Some(Confirmation::Remove(row.id.clone()));
                }
            }
            KeyCode::Enter => {
                if let Some(row) = self.view.rows.get(self.selected) {
                    if row.current && !row.pending_update && self.view.session_error.is_none() {
                        return Action::Close;
                    }
                    if let Some(error) = &row.unavailable
                        && self.view.session_error.is_none()
                    {
                        self.status = format!("尚未使用：{error}；e编辑修复");
                    } else {
                        let details = format!(
                            "{}\n确认{}？{}\n已保存候选：\n{}\n原运行：{}",
                            self.view.session_error.as_deref().unwrap_or(""),
                            if row.pending_update {
                                "应用此模型更新"
                            } else if self.view.session_error.is_some() {
                                "在原Thread重试恢复"
                            } else {
                                "使用此模型"
                            },
                            "保留历史与草稿，不改变默认",
                            row.settings_summary,
                            row.running_identity
                                .as_deref()
                                .unwrap_or("当前选用另一模型/尚未启动")
                        );
                        self.confirmation = Some(Confirmation::Use {
                            id: row.id.clone(),
                            version: self.view.version.clone(),
                            details,
                        });
                    }
                }
            }
            _ => {}
        }
        Action::Continue
    }

    fn dirty(&self) -> bool {
        match &self.page {
            Page::Form(form) => form.dirty(),
            _ => false,
        }
    }

    fn open_form(&mut self, id: Option<String>) {
        if let Some(error) = &self.view.write_error {
            self.status = format!("配置只读：{error}");
            return;
        }
        match ModelForm::new(&self.view, id) {
            Ok(form) => {
                self.page = Page::Form(Box::new(form));
                self.status = "Tab/↑↓移动字段；←→切换选项；Ctrl+S保存；Esc返回".to_owned();
            }
            Err(error) => self.status = error,
        }
    }

    fn save_form(&mut self, confirm_shared: bool) -> Action {
        let Page::Form(form) = &self.page else {
            return Action::Continue;
        };
        match form.edit(confirm_shared) {
            Ok(edit) => {
                if !confirm_shared
                    && !form.affected.is_empty()
                    && (form.original_service.as_ref() != Some(&edit.service)
                        || edit.secret.is_some())
                {
                    self.confirmation = Some(Confirmation::SaveShared);
                    return Action::Continue;
                }
                Action::Command(Command::SaveModel(Box::new(edit)))
            }
            Err(error) => {
                self.status = error;
                Action::Continue
            }
        }
    }

    fn confirmation_text(&self) -> String {
        match &self.confirmation {
            Some(Confirmation::Use { details, .. }) => details.clone(),
            Some(Confirmation::Remove(id)) => format!("确认移除 {id}？若为当前模型将停止使用；若为默认将清空默认。历史保留，不自动换服务。"),
            Some(Confirmation::Restore) => "确认恢复上一次有效备份？本次文件更改保留为备份/坏文件，当前模型实例不会自动变化。".to_owned(),
            Some(Confirmation::Empty) => "确认新建空配置？会清空服务、模型、默认和工具设置；原文件有备份，坏文件另行保留。".to_owned(),
            Some(Confirmation::SaveShared) => if let Page::Form(form) = &self.page { format!("共享服务会影响：{}。确认保存？", form.affected.join("、")) } else { String::new() },
            Some(Confirmation::ReloadDraft) => "确认加载最新文件并保留你的修改字段？未改字段采用最新文件；若模型/服务已删除则保留原草稿并说明。".to_owned(),
            Some(Confirmation::Discard) => "有未保存输入。Enter放弃并返回，Esc保留继续编辑；Ctrl+S可以保存。".to_owned(),
            Some(Confirmation::Exit) => "有未保存输入。Enter放弃并退出，Esc保留继续编辑；Ctrl+S可以保存。".to_owned(),
            None => String::new(),
        }
    }

    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>) {
        if let Some(selector) = &mut self.selector {
            let (title, width, height) = selector.presentation();
            let area = super::modal::area(frame.area(), width, height);
            let inner = super::modal::panel(frame, area, title);
            selector.draw(frame, inner);
            return;
        }
        if let Some(configuration) = &mut self.configuration
            && matches!(self.page, Page::List)
        {
            let (title, width, height) = configuration.presentation();
            let area = super::modal::area(frame.area(), width, height);
            let inner = super::modal::panel(frame, area, title);
            configuration.draw(frame, inner);
            return;
        }
        let title = if self.help {
            "模型管理帮助"
        } else if self.confirmation.is_some() {
            "确认操作"
        } else {
            match self.page {
                Page::Form(_) => "模型参数",
                Page::Config => "配置文件",
                Page::List => "模型管理",
            }
        };
        let area = super::modal::area(
            frame.area(),
            94,
            if matches!(self.page, Page::Form(_)) || self.help {
                30
            } else {
                20
            },
        );
        let inner = super::modal::panel(frame, area, title);
        if inner.height == 0 || inner.width == 0 {
            return;
        }
        let footer_height = if inner.height >= 10 { 3 } else { 1 };
        let body = Rect::new(
            inner.x,
            inner.y,
            inner.width,
            inner.height.saturating_sub(footer_height),
        );
        let footer = Rect::new(
            inner.x,
            body.bottom(),
            inner.width,
            footer_height.min(inner.height),
        );
        if self.help {
            let text = format!(
                "当前反馈：{}\n\n列表：↑↓选择 Enter使用 a添加 e编辑 d移除 s设默认 t问答 g工具 m能力 c配置 r重载 Esc返回\n表单：Tab/↑↓字段 ←→选项 F6高级 Ctrl+S保存 Ctrl+R加载最新并保留修改 Ctrl+O打开配置 Esc返回\n配置：o打开 r重载 b恢复  n明确新建空配置\n本机密钥遮蔽且不回填；留空保留旧引用。高级服务参数仅发送显式选项；Chat按明确方言支持思考；Responses开启/opaque签名仍拒绝。\n↑↓/PgUp/PgDn滚动 · F1/Esc回原页面",
                self.status
            );
            draw_scrolled(frame, body, &text, &mut self.detail_scroll);
        } else if self.confirmation.is_some() {
            draw_scrolled(
                frame,
                body,
                &self.confirmation_text(),
                &mut self.confirmation_scroll,
            );
        } else {
            match &mut self.page {
                Page::Form(form) => form.draw(frame, body),
                Page::Config => {
                    let text = format!(
                        "唯一配置文件：\n{}\n\n{}\n{}\n\no打开系统编辑器（保存后r重载）\nr重新加载 · b恢复备份 · \nn明确新建空配置 · Esc返回\n↑↓/PgUp/PgDn滚动",
                        self.view.path.display(),
                        self.view.file_error.as_deref().unwrap_or("文件结构已接受"),
                        self.view
                            .write_error
                            .as_deref()
                            .unwrap_or("应用可写；绑定仓库写入禁止")
                    );
                    draw_scrolled(frame, body, &text, &mut self.detail_scroll);
                }
                Page::List => {
                    if self.view.rows.is_empty() {
                        frame.render_widget(
                            Paragraph::new(format!(
                                "暂无模型\n{}\na添加 · c配置/修复 · r重载 · Esc返回",
                                self.view
                                    .file_error
                                    .as_deref()
                                    .unwrap_or("先保存，再独立选择使用或设默认")
                            ))
                            .wrap(Wrap { trim: false }),
                            body,
                        );
                    } else {
                        let list_height = body.height.saturating_sub(3).max(1).min(body.height);
                        let list = Rect::new(body.x, body.y, body.width, list_height);
                        self.list_state.select(Some(self.selected));
                        let items = self
                            .view
                            .rows
                            .iter()
                            .map(|row| {
                                ListItem::new(format!(
                                    "{} {}{}{}",
                                    if row.current { "[当前]" } else { " " },
                                    row.label,
                                    if row.default { " [默认]" } else { "" },
                                    if row.pending_update {
                                        " [待应用]"
                                    } else if row.unavailable.is_some() {
                                        " [缺凭据]"
                                    } else {
                                        " [未测试]"
                                    }
                                ))
                            })
                            .collect::<Vec<_>>();
                        frame.render_stateful_widget(
                            List::new(items).highlight_style(Style::default().bg(theme::SELECTED)),
                            list,
                            &mut self.list_state,
                        );
                        if let Some(row) = self.view.rows.get(self.selected) {
                            let detail = Rect::new(
                                body.x,
                                list.bottom(),
                                body.width,
                                body.height.saturating_sub(list.height),
                            );
                            frame.render_widget(
                                Paragraph::new(format!(
                                    "已保存：{}\n当前运行：{}\n思考能力：{}\n问答：{}\n工具：{}\n{}\nID:{} · {}",
                                    row.identity,
                                    row.running_identity.as_deref().unwrap_or("未使用此模型"),
                                    row.capability_summary,
                                    row.text_probe.as_deref().unwrap_or("未测试"),
                                    row.tool_probe.as_deref().unwrap_or("未测试"),
                                    self.view
                                        .testing
                                        .as_deref()
                                        .unwrap_or("测试仅本次样本；问答与工具分别验证"),
                                    row.id,
                                    row.unavailable
                                        .as_deref()
                                        .unwrap_or("Enter使用；保存后仍需主动选择")
                                ))
                                .wrap(Wrap { trim: false })
                                .scroll((self.detail_scroll, 0)),
                                detail,
                            );
                        }
                    }
                }
            }
        }
        let hints = if self.confirmation.is_some() {
            "Enter确认 Esc保留 Pg↓更多"
        } else {
            match &self.page {
                Page::Form(_) => "Tab/↑↓字段 ←→选项 Ctrl+S保存 Ctrl+R重载 Ctrl+O打开 Esc返回",
                Page::Config => "o打开 r重载 b恢复  n新建 Esc返回",
                Page::List => "a添加 e编辑 d移除 s默认 Enter使用 c配置 r重载 Esc返回",
            }
        };
        frame.render_widget(
            Paragraph::new(if footer.height > 1 {
                format!("{}\n{hints}", self.status)
            } else if self.confirmation.is_some() {
                hints.to_owned()
            } else {
                format!("F1帮助/反馈 {hints}")
            })
            .wrap(Wrap { trim: false })
            .style(Style::default().fg(theme::ACCENT)),
            footer,
        );
    }
}

impl ModelForm {
    fn new(view: &View, profile_id: Option<String>) -> Result<Self, String> {
        let document = view
            .document
            .as_ref()
            .ok_or("配置无效；c打开修复/恢复，或明确新建空配置")?;
        let mut form = Self {
            expected_version: view.version.clone(),
            fields: (0..LABELS.len()).map(|_| InputEditor::default()).collect(),
            focus: 18,
            original: Vec::new(),
            profile_id: profile_id.clone(),
            service_id: None,
            services: document.models.services.keys().cloned().collect(),
            service_index: 0,
            protocol: 0,
            backend: 0,
            reasoning_mode: 0,
            reasoning_effort: None,
            custom_dialect: 0,
            auth: 0,
            extra: 0,
            keep_reference: None,
            affected: Vec::new(),
            original_service: None,
            original_profile_display: None,
            allowed_efforts: Vec::new(),
            original_extra: 0,
            service_baseline: Vec::new(),
            advanced: false,
            profile_only: false,
        };
        for (index, value) in [
            (10, "8192"),
            (13, "15"),
            (14, "300"),
            (15, "30"),
            (16, "300"),
        ] {
            form.fields[index] = value.to_owned().into();
        }
        if let Some(id) = profile_id {
            let profile = document
                .models
                .profiles
                .get(&id)
                .ok_or("模型已被删除，请重载后添加")?;
            form.original_profile_display = profile.display_name.clone();
            form.reasoning_mode = match profile.reasoning {
                codebase_agent::ReasoningPolicy::Off => 0,
                codebase_agent::ReasoningPolicy::ServiceDefault => 1,
                codebase_agent::ReasoningPolicy::Enabled { .. } => 2,
            };
            form.reasoning_effort = profile.reasoning.effort().map(str::to_owned);
            for (index, value) in [
                (0, profile.display_name.as_deref().unwrap_or(&id).to_owned()),
                (1, profile.model.clone()),
                (3, profile.context_window_tokens.to_string()),
                (10, profile.max_output_tokens.to_string()),
                (11, profile.output_reserve_tokens.to_string()),
                (12, profile.compact_threshold_tokens.to_string()),
                (13, profile.connect_timeout_seconds.to_string()),
                (14, profile.read_timeout_seconds.to_string()),
                (15, profile.wait_notice_seconds.to_string()),
                (16, profile.request_deadline_seconds.to_string()),
            ] {
                form.fields[index] = value.into();
            }
            form.protocol = usize::from(profile.protocol == "responses");
            form.service_index = form
                .services
                .iter()
                .position(|id| id == &profile.service)
                .unwrap()
                + 1;
            form.load_service(view);
        }
        form.refresh_choices(view);
        form.original = form.values();
        form.service_baseline = form.values();
        form.refresh_choices(view);
        form.original = form.values();
        Ok(form)
    }
    fn catalog(
        view: &View,
        service: &str,
        model: &crate::model_catalog::CatalogModel,
        profile: Option<String>,
    ) -> Result<Self, String> {
        let is_new = profile.is_none();
        let mut form = Self::new(view, profile)?;
        form.service_index = form
            .services
            .iter()
            .position(|id| id == service)
            .ok_or("接入已删除")?
            + 1;
        form.load_service(view);
        form.profile_only = true;
        form.focus = 0;
        if is_new {
            form.fields[0] = model.label.clone().into();
            form.fields[1] = model.id.clone().into();
            form.fields[3] = model
                .context
                .map_or(String::new(), |value| value.to_string())
                .into();
            form.fields[10] = model
                .output
                .map_or(String::new(), |value| value.to_string())
                .into();
            form.fields[11].clear();
            form.fields[12].clear();
        }
        form.refresh_choices(view);
        if let Some(effort) = &model.effort {
            form.allowed_efforts = effort.levels.clone();
        }
        form.original = form.values();
        form.service_baseline = form.values();
        Ok(form)
    }
    fn values(&self) -> Vec<String> {
        self.fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                if index == 23 {
                    String::new()
                } else {
                    field.text.clone()
                }
            })
            .collect()
    }
    fn dirty(&self) -> bool {
        self.values() != self.original
    }
    fn is_choice(&self) -> bool {
        matches!(self.focus, 2 | 4 | 7 | 17 | 18 | 19 | 20 | 21 | 23)
    }

    fn reasoning_policy(&self) -> codebase_agent::ReasoningPolicy {
        match self.reasoning_mode {
            0 => codebase_agent::ReasoningPolicy::Off,
            1 => codebase_agent::ReasoningPolicy::ServiceDefault,
            _ => codebase_agent::ReasoningPolicy::Enabled {
                effort: self.reasoning_effort.clone(),
            },
        }
    }
    fn declaration(&self) -> Option<codebase_agent::ReasoningDeclaration> {
        if self.backend != 0 || self.custom_dialect == 0 {
            return None;
        }
        Some(codebase_agent::ReasoningDeclaration {
            dialect: if self.custom_dialect == 1 {
                codebase_agent::ReasoningDialect::Deepseek
            } else {
                codebase_agent::ReasoningDialect::Mimo
            },
            supported_levels: self.fields[22]
                .text
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect(),
        })
    }
    fn reasoning_available(&self) -> bool {
        self.protocol == 0 && (self.backend != 0 || self.custom_dialect != 0)
    }
    fn saved_capability<'a>(
        &self,
        view: &'a View,
    ) -> Option<&'a crate::model_capabilities::CapabilityView> {
        let capability = self
            .profile_id
            .as_ref()
            .and_then(|id| view.capabilities.get(id))?;
        let backend = [
            ServiceBackend::Custom,
            ServiceBackend::DeepseekSdk,
            ServiceBackend::MimoApiSdk,
            ServiceBackend::MimoTokenPlanSdk,
        ][self.backend];
        let endpoint = if self.fields[6].text.trim().is_empty() {
            backend
                .provider()
                .map_or("", codebase_agent::SdkProvider::endpoint)
        } else {
            self.fields[6].text.trim()
        };
        let same_service = self
            .profile_id
            .as_ref()
            .and_then(|id| view.document.as_ref()?.models.profiles.get(id))
            .is_some_and(|profile| Some(&profile.service) == self.service_id.as_ref());
        (same_service
            && capability.backend == backend
            && capability.model == self.fields[1].text.trim()
            && capability.endpoint.trim_end_matches('/') == endpoint.trim_end_matches('/')
            && [4, 7, 8, 9].iter().all(|index| {
                self.fields[*index].text
                    == self
                        .service_baseline
                        .get(*index)
                        .cloned()
                        .unwrap_or_default()
            }))
        .then_some(capability)
    }
    fn reasoning_levels(&self, view: &View) -> Vec<String> {
        if self.protocol != 0 {
            return Vec::new();
        }
        if let Some(metadata) = self.catalog_metadata(view) {
            return metadata
                .levels
                .iter()
                .filter(|level| {
                    matches!(level.as_str(), "low" | "high" | "max")
                        && (self.backend == 1
                            || self.declaration().is_some_and(|declaration| {
                                declaration.supported_levels.contains(level)
                            }))
                })
                .cloned()
                .collect();
        }
        if self.backend == 1 {
            if let Some(capability) = self.saved_capability(view) {
                return capability
                    .levels
                    .iter()
                    .filter(|level| matches!(level.as_str(), "low" | "high" | "max"))
                    .cloned()
                    .collect();
            }
            return ["low", "high", "max"]
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        self.declaration()
            .filter(|declaration| declaration.dialect == codebase_agent::ReasoningDialect::Deepseek)
            .map_or(Vec::new(), |declaration| declaration.supported_levels)
    }
    fn visible_order(&self) -> Vec<usize> {
        if self.profile_only {
            return [0, 1, 2, 3, 10, 19, 20, 23, 11, 12, 13, 14, 15, 16]
                .into_iter()
                .filter(|index| {
                    (*index < 11 || matches!(*index, 19 | 20 | 23) || self.advanced)
                        && (*index != 20 || !self.allowed_efforts.is_empty())
                })
                .collect();
        }
        let has_effort =
            self.backend == 1 || self.custom_dialect == 1 || self.reasoning_effort.is_some();
        [18, 0, 1, 19, 20, 23]
            .into_iter()
            .chain(2..18)
            .chain(21..23)
            .filter(|index| {
                (*index != 20 || has_effort)
                    && (self.advanced || matches!(*index, 0..=9 | 18 | 19 | 20 | 23))
            })
            .collect()
    }

    fn catalog_metadata<'a>(
        &self,
        view: &'a View,
    ) -> Option<&'a crate::model_capabilities::CapabilityMetadata> {
        let service = self.service_id.as_ref()?;
        if view.document.as_ref()?.models.services.get(service) != self.original_service.as_ref() {
            return None;
        }
        view.catalogs
            .get(service)?
            .models
            .iter()
            .find(|model| model.id == self.fields[1].text.trim())?
            .effort
            .as_ref()
    }

    fn load_service(&mut self, view: &View) {
        self.service_id = self
            .service_index
            .checked_sub(1)
            .map(|index| self.services[index].clone());
        self.keep_reference = None;
        self.original_service = None;
        self.fields[9].clear();
        self.affected.clear();
        self.custom_dialect = 0;
        self.fields[22].clear();
        if let Some(id) = &self.service_id {
            let document = view.document.as_ref().unwrap();
            let service = &document.models.services[id];
            self.original_service = Some(service.clone());
            if let Some(declaration) = &service.reasoning {
                self.custom_dialect =
                    if declaration.dialect == codebase_agent::ReasoningDialect::Deepseek {
                        1
                    } else {
                        2
                    };
                self.fields[22] = declaration.supported_levels.join(",").into();
            }
            self.backend = match service.backend {
                ServiceBackend::Custom => 0,
                ServiceBackend::DeepseekSdk => 1,
                ServiceBackend::MimoApiSdk => 2,
                ServiceBackend::MimoTokenPlanSdk => 3,
            };
            self.fields[5] = service
                .display_name
                .as_deref()
                .unwrap_or(id)
                .to_owned()
                .into();
            self.fields[6] = service.base_url.clone().into();
            self.fields[8].clear();
            self.auth = match &service.auth {
                Authentication::None => 0,
                Authentication::BearerEnv { variable } => {
                    self.fields[8] = variable.clone().into();
                    1
                }
                Authentication::LocalCredential { reference } => {
                    self.keep_reference = Some(reference.clone());
                    2
                }
            };
            self.extra = if service.extra_body.get("thinking").is_some() {
                1
            } else if service.extra_body.get("reasoning_effort").is_some() {
                2
            } else {
                0
            };
            self.original_extra = self.extra;
            self.affected = document
                .models
                .profiles
                .iter()
                .filter(|(profile_id, profile)| {
                    profile.service == *id && self.profile_id.as_ref() != Some(profile_id)
                })
                .map(|(id, profile)| profile.display_name.clone().unwrap_or_else(|| id.clone()))
                .collect();
        } else {
            for index in [5, 6, 8] {
                self.fields[index].clear();
            }
            self.backend = 0;
            self.auth = 0;
            self.extra = 0;
            self.original_extra = 0;
        }
    }
    fn refresh_choices(&mut self, view: &View) {
        self.allowed_efforts = self.reasoning_levels(view);
        self.fields[19] = ["关闭（显式）", "服务默认（可能开启）", "开启"][self.reasoning_mode]
            .to_owned()
            .into();
        self.fields[20] = self
            .reasoning_effort
            .clone()
            .unwrap_or_else(|| "模型默认档（不发送effort）".to_owned())
            .into();
        self.fields[21] = [
            "未知/不声明",
            "DeepSeek：thinking.type + reasoning_effort / reasoning_content",
            "MiMo：thinking.type / reasoning_content（仅启停）",
        ][self.custom_dialect]
            .to_owned()
            .into();
        let source = if let Some(metadata) = self.catalog_metadata(view) {
            format!(
                "当前端点实际effort：{}；默认{}",
                metadata.levels.join("/"),
                metadata.default_level.as_deref().unwrap_or("未提供")
            )
        } else {
            match self.backend {
                1 => self.saved_capability(view).map_or(
                    "DeepSeek官方文档回退（非实时API）；保存后F7刷新".to_owned(),
                    |capability| capability.summary(),
                ),
                2 => "MiMo API官方兼容启停；无low/high/max".to_owned(),
                3 => "MiMo Token Plan独立启停；不共用API发现资料".to_owned(),
                _ if self.custom_dialect != 0 => {
                    "用户显式声明：固定thinking.type / reasoning_content映射；effort仅声明列表"
                        .to_owned()
                }
                _ => "未知：F6声明自定义Chat兼容方言后可开启；不猜OpenAI兼容能力".to_owned(),
            }
        };
        self.fields[23] =
            format!("{source}；关闭/默认/开启是profile策略，替代旧服务关闭参数；思考正文暂不展示")
                .into();

        self.fields[18] = [
            "custom（自定义）",
            "DeepSeek SDK",
            "MiMo API SDK",
            "MiMo Token Plan SDK",
        ][self.backend]
            .to_owned()
            .into();
        self.fields[2] = PROTOCOLS[self.protocol].to_owned().into();
        self.fields[7] = AUTHS[self.auth].to_owned().into();
        self.fields[17] = if self.extra == self.original_extra
            && self.original_service.as_ref().is_some_and(|service| {
                service
                    .extra_body
                    .as_object()
                    .is_some_and(|body| body.len() > 1)
            }) {
            "保留现有 thinking.disabled + reasoning_effort.none；←→可替换"
                .to_owned()
                .into()
        } else {
            EXTRAS[self.extra].to_owned().into()
        };
        self.fields[4] = self
            .service_id
            .as_ref()
            .map(|id| {
                format!(
                    "{} ({id})",
                    view.document.as_ref().unwrap().models.services[id]
                        .display_name
                        .as_deref()
                        .unwrap_or(id)
                )
            })
            .unwrap_or_else(|| "新增服务".to_owned())
            .into();
    }
    fn handle_key(&mut self, key: KeyEvent, view: &View) {
        if key.code == KeyCode::F(6) {
            self.advanced = !self.advanced;
            if !self.advanced && ((10..18).contains(&self.focus) || matches!(self.focus, 21 | 22)) {
                self.focus = 9;
            }
            return;
        }
        let visible = self.visible_order();
        let position = visible
            .iter()
            .position(|index| *index == self.focus)
            .unwrap_or(0);
        match key.code {
            KeyCode::Tab | KeyCode::Down | KeyCode::Enter => {
                self.focus = visible[(position + 1).min(visible.len() - 1)]
            }
            KeyCode::BackTab | KeyCode::Up => self.focus = visible[position.saturating_sub(1)],
            KeyCode::PageDown => self.focus = visible[(position + 5).min(visible.len() - 1)],
            KeyCode::PageUp => self.focus = visible[position.saturating_sub(5)],
            KeyCode::Left | KeyCode::Right if self.is_choice() => {
                let direction = if key.code == KeyCode::Right { 1 } else { -1 };
                match self.focus {
                    2 => self.protocol = cycle(self.protocol, 2, direction),
                    4 => {
                        self.service_index =
                            cycle(self.service_index, self.services.len() + 1, direction);
                        self.load_service(view);
                    }
                    7 => self.auth = cycle(self.auth, 3, direction),
                    17 => self.extra = cycle(self.extra, 3, direction),
                    19 => {
                        self.reasoning_mode = cycle(
                            self.reasoning_mode,
                            if self.reasoning_available() { 3 } else { 1 },
                            direction,
                        );
                        if self.reasoning_mode != 2 {
                            self.reasoning_effort = None;
                        }
                    }
                    20 => {
                        let mut options = vec![None];
                        options.extend(self.reasoning_levels(view).into_iter().map(Some));
                        let index = options
                            .iter()
                            .position(|effort| *effort == self.reasoning_effort)
                            .unwrap_or(0);
                        self.reasoning_effort =
                            options[cycle(index, options.len(), direction)].clone();
                    }
                    21 => self.custom_dialect = cycle(self.custom_dialect, 3, direction),
                    18 => {
                        self.backend = cycle(self.backend, 4, direction);
                        if self.backend > 0 {
                            self.protocol = 0;
                            self.extra = 1;
                            if self.fields[6].text.trim().is_empty()
                                || [
                                    codebase_agent::SdkProvider::DeepSeek.endpoint(),
                                    codebase_agent::SdkProvider::MimoApi.endpoint(),
                                    codebase_agent::SdkProvider::MimoTokenPlan.endpoint(),
                                ]
                                .contains(&self.fields[6].text.as_str())
                            {
                                self.fields[6] = [
                                    "",
                                    codebase_agent::SdkProvider::DeepSeek.endpoint(),
                                    codebase_agent::SdkProvider::MimoApi.endpoint(),
                                    codebase_agent::SdkProvider::MimoTokenPlan.endpoint(),
                                ][self.backend]
                                    .to_owned()
                                    .into();
                            }
                            if self.auth == 0 {
                                self.auth = 2;
                            }
                        }
                    }
                    _ => {}
                }
                self.refresh_choices(view);
                if self.focus == 4 {
                    self.service_baseline = self.values();
                }
            }
            KeyCode::Char(ch)
                if !key.modifiers.contains(KeyModifiers::CONTROL) && !self.is_choice() =>
            {
                self.fields[self.focus].insert(&ch.to_string())
            }
            code if !self.is_choice() => self.fields[self.focus].edit_key(code, usize::MAX),
            _ => {}
        }
        self.refresh_choices(view);
    }
    fn edit(&self, confirm_shared: bool) -> Result<ModelEdit, String> {
        if self.reasoning_mode != 0 && !self.reasoning_available() {
            return Err(
                "思考能力未知或Responses不支持开启；高级/文件明确声明兼容Chat方言，或选择关闭"
                    .to_owned(),
            );
        }
        if let Some(effort) = &self.reasoning_effort
            && self.reasoning_mode == 2
            && !self.allowed_efforts.contains(effort)
        {
            return Err("当前接入不支持所选effort；档位未自动替换，请重新选择".to_owned());
        }
        let text = |index: usize| self.fields[index].text.trim().to_owned();
        let number = |index: usize| {
            text(index)
                .parse::<u64>()
                .map_err(|_| format!("{}必须为整数", LABELS[index]))
        };
        if text(0).is_empty() || text(1).is_empty() || text(5).is_empty() {
            return Err("模型显示名、模型ID和服务显示名必须填写".to_owned());
        }
        let context = number(3)?;
        let max_output = number(10)?;
        let reserve = if text(11).is_empty() {
            max_output
        } else {
            number(11)?
        };
        let threshold = if text(12).is_empty() {
            context.saturating_sub(reserve).saturating_mul(80) / 100
        } else {
            number(12)?
        };
        let secret = (self.auth == 2 && !self.fields[9].text.is_empty())
            .then(|| self.fields[9].text.clone());
        let auth = match self.auth {
            0 => Authentication::None,
            1 => Authentication::BearerEnv { variable: text(8) },
            _ => Authentication::LocalCredential {
                reference: self
                    .keep_reference
                    .clone()
                    .or_else(|| secret.as_ref().map(|_| "pending-new-key".to_owned()))
                    .ok_or("请录入本机密钥；编辑原本机来源时留空可保留旧密钥")?,
            },
        };
        Ok(ModelEdit {
            expected_version: self.expected_version.clone(),
            profile_id: self.profile_id.clone(),
            service_id: self.service_id.clone(),
            confirm_shared,
            secret,
            profile: ProfileSettings {
                visible: true,
                display_name: if self.profile_id.is_some() && text(0) == self.original[0] {
                    self.original_profile_display.clone()
                } else {
                    Some(text(0))
                },
                service: String::new(),
                model: text(1),
                protocol: PROTOCOLS[self.protocol].to_owned(),
                reasoning: self.reasoning_policy(),
                context_window_tokens: context,
                max_output_tokens: max_output,
                output_reserve_tokens: reserve,
                compact_threshold_tokens: threshold,
                connect_timeout_seconds: number(13)?,
                read_timeout_seconds: number(14)?,
                wait_notice_seconds: number(15)?,
                request_deadline_seconds: number(16)?,
            },
            service: ServiceSettings {
                backend: [
                    ServiceBackend::Custom,
                    ServiceBackend::DeepseekSdk,
                    ServiceBackend::MimoApiSdk,
                    ServiceBackend::MimoTokenPlanSdk,
                ][self.backend],
                display_name: if self.original_service.as_ref().is_some_and(|service| {
                    service
                        .display_name
                        .as_deref()
                        .unwrap_or(self.service_id.as_deref().unwrap_or(""))
                        == text(5)
                }) {
                    self.original_service.as_ref().unwrap().display_name.clone()
                } else {
                    Some(text(5))
                },
                base_url: text(6),
                auth,
                reasoning: self.declaration(),
                extra_body: if self.extra == self.original_extra
                    && let Some(service) = &self.original_service
                {
                    service.extra_body.clone()
                } else {
                    match self.extra {
                        1 => json!({"thinking":{"type":"disabled"}}),
                        2 => json!({"reasoning_effort":"none"}),
                        _ => json!({}),
                    }
                },
            },
        })
    }
    fn rebase(&mut self, view: &View) -> Result<(), String> {
        let mut latest = Self::new(view, self.profile_id.clone())?;
        let changed = self
            .fields
            .iter()
            .enumerate()
            .filter(|(index, field)| {
                *index != 23
                    && field.text
                        != if matches!(*index, 5 | 6 | 7 | 8 | 9 | 17 | 18 | 21 | 22) {
                            self.service_baseline[*index].clone()
                        } else {
                            self.original[*index].clone()
                        }
            })
            .map(|(index, field)| (index, field.text.clone()))
            .collect::<Vec<_>>();
        if changed.iter().any(|(index, _)| *index == 4) {
            latest.service_index = match &self.service_id {
                Some(id) => latest
                    .services
                    .iter()
                    .position(|value| value == id)
                    .map(|index| index + 1)
                    .ok_or("草稿所选服务已删除；原草稿保留，请重新选择服务")?,
                None => 0,
            };
            latest.load_service(view);
            latest.refresh_choices(view);
            latest.service_baseline = latest.values();
        } else if self.service_id != latest.service_id
            && changed
                .iter()
                .any(|(index, _)| matches!(*index, 5 | 6 | 7 | 8 | 9 | 17 | 18 | 21 | 22))
        {
            return Err("模型的服务引用已变化；原草稿保留，请重新选择要编辑的服务".to_owned());
        }
        let replacing_local_key = self.auth == 2 && changed.iter().any(|(index, _)| *index == 9);
        for (index, value) in changed {
            match index {
                2 => latest.protocol = self.protocol,
                4 => {}
                7 => latest.auth = self.auth,
                17 => latest.extra = self.extra,
                18 => latest.backend = self.backend,
                19 => latest.reasoning_mode = self.reasoning_mode,
                20 => latest.reasoning_effort = self.reasoning_effort.clone(),
                21 => latest.custom_dialect = self.custom_dialect,
                _ => latest.fields[index] = value.into(),
            }
        }
        if replacing_local_key {
            latest.auth = 2;
        }
        latest.refresh_choices(view);
        latest.focus = self.focus;
        latest.advanced = self.advanced;
        *self = latest;
        Ok(())
    }
    fn draw(&mut self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        if area.height == 0 {
            return;
        }
        let mut lines = Vec::<Line<'static>>::new();
        let mut focus_line = 0;
        for (position, index) in self.visible_order().into_iter().enumerate() {
            let label = LABELS[index];
            if index == self.focus {
                focus_line = lines.len();
            }
            let mut value = if index == 9 {
                if self.fields[9].text.is_empty() {
                    "（留空保留旧引用；不回显旧密钥）".to_owned()
                } else {
                    "•".repeat(self.fields[9].text.chars().count().min(20))
                }
            } else {
                self.fields[index].text.clone()
            };
            if index == self.focus && !self.is_choice() && index != 9 {
                value.insert(self.fields[index].cursor_byte, '▏');
            }
            let text = format!(
                "{}{}. {}\n{}",
                if index == self.focus { "▶ " } else { "  " },
                position + 1,
                label,
                if value.is_empty() {
                    "（未填写）".to_owned()
                } else {
                    value
                }
            );
            for row in super::wrap_conversation(&text, area.width) {
                if index == self.focus && row.contains('▏') {
                    focus_line = lines.len();
                }
                lines.push(Line::raw(row));
            }
            lines.push(Line::raw(""));
        }
        if !self.affected.is_empty() {
            lines.push(Line::raw(format!(
                "共享服务影响：{}",
                self.affected.join("、")
            )));
        }
        let offset = focus_line
            .saturating_sub(usize::from(area.height) / 3)
            .min(lines.len().saturating_sub(usize::from(area.height)));
        frame.render_widget(
            Paragraph::new(lines).scroll((offset.min(u16::MAX as usize) as u16, 0)),
            area,
        );
    }
}

fn cycle(value: usize, count: usize, direction: i32) -> usize {
    ((value as i32 + direction).rem_euclid(count as i32)) as usize
}

fn draw_scrolled(frame: &mut ratatui::Frame<'_>, area: Rect, text: &str, scroll: &mut u16) {
    let lines = super::wrap_conversation(text, area.width);
    let maximum = lines
        .len()
        .saturating_sub(usize::from(area.height))
        .min(u16::MAX as usize) as u16;
    *scroll = (*scroll).min(maximum);
    frame.render_widget(Paragraph::new(lines.join("\n")).scroll((*scroll, 0)), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_store::ConfigStore;
    use crate::model_management::ModelManagement;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn view(contents: &str) -> View {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "management-view-{}-{stamp}.json",
            std::process::id()
        ));
        std::fs::write(&path, contents).unwrap();
        let store = ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load().unwrap();
        let mut manager = ModelManagement::new(store, snapshot);
        manager.set_current(Some("strata".to_owned()));
        let view = manager.view();
        std::fs::remove_file(path).unwrap();
        view
    }
    fn example() -> View {
        view(include_str!("../../config.example.json"))
    }
    #[test]
    fn configure_is_provider_first_and_catalog_completion_requires_real_capacity() {
        let original = example();
        let mut state = ManagementState::selection(original.clone());
        state.handle_key(key(KeyCode::F(2)));
        assert!(state.configuration.is_some() && state.selector.is_none());
        assert!(rendered(&mut state, 100, 30).contains("SDK"));
        assert!(rendered(&mut state, 100, 30).contains("Custom"));
        state.handle_key(key(KeyCode::Enter));
        assert!(rendered(&mut state, 100, 30).contains("API key"));
        state.handle_key(key(KeyCode::Esc));
        state.handle_key(key(KeyCode::Esc));
        assert!(state.selector.is_some());
        let model = crate::model_catalog::CatalogModel {
            id: "discovered".to_owned(),
            label: "目录模型".to_owned(),
            context: None,
            output: None,
            effort: None,
            context_source: "未提供".to_owned(),
            output_source: "未提供".to_owned(),
        };
        let mut form = ModelForm::catalog(&original, "strata", &model, None).unwrap();
        assert_eq!(form.focus, 0);
        assert!(!form.visible_order().contains(&18));
        assert!(form.edit(false).is_err());
        form.fields[3] = "65536".to_owned().into();
        form.fields[10] = "4096".to_owned().into();
        assert_eq!(form.edit(false).unwrap().profile.model, "discovered");
    }
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn ctrl(ch: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }
    fn rendered(state: &mut ManagementState, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| state.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                let mut row = String::new();
                let mut x = 0;
                while x < width {
                    let symbol = buffer[(x, y)].symbol();
                    row.push_str(symbol);
                    x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                }
                row
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn probe_keys_dispatch_independent_checks_and_escape_cancels_without_closing() {
        let mut state = ManagementState::new(example());
        assert!(matches!(
            state.handle_key(key(KeyCode::Char('t'))),
            Action::Command(Command::StartProbe {
                kind: crate::model_probe::ProbeKind::Text,
                ..
            })
        ));
        assert!(matches!(
            state.handle_key(key(KeyCode::Char('g'))),
            Action::Command(Command::StartProbe {
                kind: crate::model_probe::ProbeKind::Tools,
                ..
            })
        ));
        state.view.testing = Some("测试中".to_owned());
        assert!(matches!(
            state.handle_key(key(KeyCode::Esc)),
            Action::Command(Command::CancelActivity)
        ));
        assert!(matches!(state.handle_key(ctrl('q')), Action::Exit));
    }

    #[test]
    fn backend_choice_is_visible_in_basic_form_and_sdk_requires_key_and_uses_its_defaults() {
        let view = example();
        let mut form = ModelForm::new(&view, None).unwrap();
        assert_eq!(form.focus, 18);
        form.handle_key(key(KeyCode::Tab), &view);
        assert_eq!(form.focus, 0);
        form.handle_key(key(KeyCode::Up), &view);
        assert_eq!(form.focus, 18);
        form.handle_key(key(KeyCode::PageDown), &view);
        assert_eq!(form.focus, 2);
        form.handle_key(key(KeyCode::PageUp), &view);
        assert_eq!(form.focus, 18);
        form.handle_key(key(KeyCode::F(6)), &view);
        form.handle_key(key(KeyCode::F(6)), &view);
        assert_eq!(form.focus, 18);
        for (width, height) in [(100, 28), (36, 12)] {
            let mut state = ManagementState::new(example());
            state.open_form(None);
            let text = rendered(&mut state, width, height);
            assert!(text.contains("1. 接入方式"), "{text}");
            assert!(
                text.find("接入方式").unwrap() < text.find("模型显示名称").unwrap(),
                "{text}"
            );
            assert!(!text.contains("19. 接入方式"));
        }
        form.handle_key(key(KeyCode::Right), &view);
        assert_eq!(form.backend, 1);
        assert_eq!(
            form.fields[6].text,
            codebase_agent::SdkProvider::DeepSeek.endpoint()
        );
        assert_eq!(form.auth, 2);
        assert_eq!(form.protocol, 0);
        assert_eq!(form.extra, 1);
        form.handle_key(key(KeyCode::Right), &view);
        assert_eq!(form.backend, 2);
        assert_eq!(
            form.fields[6].text,
            codebase_agent::SdkProvider::MimoApi.endpoint()
        );
        assert!(form.fields[18].text.contains("MiMo API SDK"));
        form.handle_key(key(KeyCode::Right), &view);
        assert_eq!(form.backend, 3);
        assert_eq!(
            form.fields[6].text,
            codebase_agent::SdkProvider::MimoTokenPlan.endpoint()
        );
        assert!(form.fields[18].text.contains("MiMo Token Plan SDK"));
        assert!(form.dirty());
    }

    #[test]
    fn reasoning_controls_offer_only_supported_levels_and_preserve_explicit_drafts() {
        let view = example();
        let mut form = ModelForm::new(&view, Some("strata".to_owned())).unwrap();
        form.focus = 19;
        form.handle_key(key(KeyCode::Right), &view);
        assert_eq!(form.reasoning_mode, 0); // Unknown custom cannot silently enable.
        form.custom_dialect = 1;
        form.fields[22] = "max,low".to_owned().into();
        form.refresh_choices(&view);
        form.handle_key(key(KeyCode::Right), &view);
        form.handle_key(key(KeyCode::Right), &view);
        assert_eq!(form.reasoning_mode, 2);
        form.focus = 20;
        form.handle_key(key(KeyCode::Right), &view);
        assert_eq!(form.reasoning_effort.as_deref(), Some("max"));
        let edit = form.edit(false).unwrap();
        assert_eq!(edit.profile.reasoning.effort(), Some("max"));
        assert_eq!(
            edit.service.reasoning.unwrap().supported_levels,
            ["max", "low"]
        );
        form.backend = 3;
        form.refresh_choices(&view);
        assert!(form.edit(false).err().unwrap().contains("不支持"));
        assert_eq!(form.reasoning_effort.as_deref(), Some("max")); // Never silently change old selection.
        form.focus = 20;
        form.handle_key(key(KeyCode::Right), &view);
        assert!(form.reasoning_effort.is_none());
        assert!(form.edit(false).unwrap().profile.reasoning.may_reason());
        form.protocol = 1;
        form.refresh_choices(&view);
        assert!(form.edit(false).err().unwrap().contains("Responses"));
        let mut state = ManagementState::new(view);
        assert!(matches!(
            state.handle_key(key(KeyCode::Char('m'))),
            Action::Command(Command::RefreshCapabilities(_))
        ));
    }
    #[test]
    fn add_requires_actual_context_and_cancel_preserves_or_explicitly_discards_draft() {
        let mut state = ManagementState::new(example());
        state.handle_key(key(KeyCode::Char('a')));
        let Page::Form(form) = &mut state.page else {
            panic!("form should open")
        };
        form.fields[0] = "自定义服务 🚀".to_owned().into();
        form.fields[1] = "my-model".to_owned().into();
        form.fields[5] = "厂商".to_owned().into();
        form.fields[6] = "https://example.test/v1".to_owned().into();
        assert!(form.edit(false).err().unwrap().contains("实际上下文"));
        assert!(matches!(
            state.handle_key(key(KeyCode::Esc)),
            Action::Continue
        ));
        assert!(state.confirmation.is_some());
        state.handle_key(key(KeyCode::Esc));
        let Page::Form(form) = &state.page else {
            panic!("draft must remain")
        };
        assert_eq!(form.fields[0].text, "自定义服务 🚀");
        state.handle_key(key(KeyCode::Esc));
        state.handle_key(key(KeyCode::Enter));
        assert!(matches!(state.page, Page::List));
    }

    #[test]
    fn rename_only_does_not_confirm_shared_service_and_new_secret_does() {
        let mut state = ManagementState::new(example());
        state.open_form(Some("strata".to_owned()));
        let Page::Form(form) = &mut state.page else {
            panic!()
        };
        form.fields[0] = "新的展示名".to_owned().into();
        assert!(matches!(
            state.handle_key(ctrl('s')),
            Action::Command(Command::SaveModel(_))
        ));
        let Page::Form(form) = &mut state.page else {
            panic!()
        };
        form.auth = 2;
        form.fields[9] = "only-fake-ui-secret".to_owned().into();
        assert!(matches!(state.handle_key(ctrl('s')), Action::Continue));
        assert!(matches!(state.confirmation, Some(Confirmation::SaveShared)));
    }

    #[test]
    fn source_switch_drops_residual_secret_and_masked_key_never_enters_terminal_cells() {
        let mut state = ManagementState::new(example());
        state.open_form(Some("deepseek".to_owned()));
        let Page::Form(form) = &mut state.page else {
            panic!()
        };
        assert!(form.fields[9].text.is_empty());
        form.auth = 2;
        form.focus = 9;
        form.fields[9] = "fake-secret-must-never-render".to_owned().into();
        for (width, height) in [(100, 28), (36, 12), (22, 5)] {
            assert!(!rendered(&mut state, width, height).contains("fake-secret"));
        }
        let Page::Form(form) = &mut state.page else {
            panic!()
        };
        form.auth = 1;
        let edit = form.edit(true).unwrap();
        assert!(edit.secret.is_none());
        assert!(matches!(
            edit.service.auth,
            Authentication::BearerEnv { .. }
        ));
    }

    #[test]
    fn failed_save_keeps_fields_and_explicit_reload_replays_only_user_changes() {
        let mut state = ManagementState::new(example());
        state.open_form(Some("strata".to_owned()));
        let Page::Form(form) = &mut state.page else {
            panic!()
        };
        form.fields[0] = "my draft label".to_owned().into();
        let latest = view(
            &include_str!("../../config.example.json")
                .replace("http://127.0.0.1:8081/v1", "http://127.0.0.1:9090/v1"),
        );
        state.receive(latest.clone(), Err("changed externally".to_owned()));
        let Page::Form(form) = &state.page else {
            panic!("failure must retain form")
        };
        assert_eq!(form.fields[0].text, "my draft label");
        state.handle_key(ctrl('r'));
        assert!(matches!(
            state.handle_key(key(KeyCode::Enter)),
            Action::Command(Command::Reload)
        ));
        state.receive(latest.clone(), Ok(Effect::Reloaded));
        let Page::Form(form) = &state.page else {
            panic!()
        };
        assert_eq!(form.fields[0].text, "my draft label");
        assert_eq!(form.fields[6].text, "http://127.0.0.1:9090/v1");
        assert!(form.expected_version == latest.version);
    }

    #[test]
    fn new_model_reusing_service_adopts_latest_unedited_service_fields_after_reload() {
        let base = example();
        let mut form = ModelForm::new(&base, None).unwrap();
        form.fields[0] = "new custom model".to_owned().into();
        form.fields[1] = "new-model-id".to_owned().into();
        form.fields[3] = "262144".to_owned().into();
        form.focus = 4;
        form.handle_key(key(KeyCode::Right), &base);
        form.handle_key(key(KeyCode::Right), &base);
        assert_eq!(form.service_id.as_deref(), Some("strata"));
        let latest = view(
            &include_str!("../../config.example.json")
                .replace("http://127.0.0.1:8081/v1", "http://127.0.0.1:9090/v1"),
        );
        form.rebase(&latest).unwrap();
        assert_eq!(form.fields[6].text, "http://127.0.0.1:9090/v1");
        assert_eq!(form.fields[0].text, "new custom model");
        assert_eq!(form.service_id.as_deref(), Some("strata"));
    }

    #[test]
    fn unicode_and_advanced_fields_remain_navigable_at_wide_narrow_and_short_sizes() {
        let mut state = ManagementState::new(example());
        state.open_form(Some("strata".to_owned()));
        for (width, height) in [(100, 28), (36, 12), (22, 5)] {
            let Page::Form(form) = &mut state.page else {
                panic!()
            };
            form.focus = 0;
            form.advanced = false;
            form.fields[0] = "中文模型 🚀".to_owned().into();
            let text = rendered(&mut state, width, height);
            assert!(text.contains("中文"), "{width}x{height}: {text}");
            state.handle_key(key(KeyCode::F(6)));
            for _ in 0..25 {
                state.handle_key(key(KeyCode::Tab));
            }
            let text = rendered(&mut state, width, height);
            assert!(text.contains("声明") || text.contains("low/high") || text.contains('▏'));
            state.handle_key(key(KeyCode::F(1)));
            assert!(rendered(&mut state, width, height).contains("当前反馈"));
            state.handle_key(key(KeyCode::Esc));
        }
    }

    #[test]
    fn missing_credential_does_not_switch_and_delete_is_explicitly_confirmed() {
        let mut missing = example();
        missing.rows[0].unavailable = Some("missing credential".to_owned());
        let mut state = ManagementState::new(missing);
        state.selected = 0;
        assert!(matches!(
            state.handle_key(key(KeyCode::Enter)),
            Action::Continue
        ));
        assert!(state.status.contains("e编辑修复"));
        state.handle_key(key(KeyCode::Char('d')));
        assert!(state.confirmation_text().contains("停止使用"));
        assert!(matches!(
            state.handle_key(key(KeyCode::Enter)),
            Action::Command(Command::RemoveModel {
                stop_current: true,
                clear_default: true,
                ..
            })
        ));
    }

    #[test]
    fn apply_confirmation_freezes_its_version_and_background_refresh_keeps_selected_stable_id() {
        let mut original = example();
        let row = original
            .rows
            .iter_mut()
            .find(|row| row.id == "strata")
            .unwrap();
        row.pending_update = true;
        let original_version = original.version.clone();
        let mut state = ManagementState::new(original);
        assert!(matches!(
            state.handle_key(key(KeyCode::Enter)),
            Action::Continue
        ));
        assert!(matches!(state.confirmation, Some(Confirmation::Use { .. })));
        let mut latest = view(
            &include_str!("../../config.example.json")
                .replace("qwen3.8-flash-next-iq2_xs", "newer-address-model"),
        );
        let mut inserted = latest.rows[0].clone();
        inserted.id = "aaa-new".to_owned();
        latest.rows.insert(0, inserted);
        state.refresh(latest);
        assert_eq!(state.view.rows[state.selected].id, "strata");
        let Action::Use(id, version) = state.handle_key(key(KeyCode::Enter)) else {
            panic!("explicit confirmation should submit")
        };
        assert_eq!(id, "strata");
        assert!(version == original_version);
        assert!(version != state.view.version);
    }

    #[test]
    #[ignore = "exports actual TestBackend text for lightweight layout review"]
    fn export_management_text_renderings() {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/model-management-review");
        std::fs::create_dir_all(&directory).unwrap();
        let mut state = ManagementState::new(example());
        for (width, height) in [(100, 28), (36, 12)] {
            std::fs::write(
                directory.join(format!("list-{width}x{height}.txt")),
                rendered(&mut state, width, height),
            )
            .unwrap();
        }
        state.open_form(Some("strata".to_owned()));
        let Page::Form(form) = &mut state.page else {
            panic!()
        };
        form.fields[0] = "通用厂商模型 🚀".to_owned().into();
        for (width, height) in [(100, 28), (36, 12), (22, 5)] {
            std::fs::write(
                directory.join(format!("form-{width}x{height}.txt")),
                rendered(&mut state, width, height),
            )
            .unwrap();
        }
        let mut state = ManagementState::new(view("bad configuration"));
        state.handle_key(key(KeyCode::Char('c')));
        std::fs::write(
            directory.join("repair-36x12.txt"),
            rendered(&mut state, 36, 12),
        )
        .unwrap();
    }
}
