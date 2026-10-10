//! Service configuration wizard. File/credential/network operations remain application commands.
use super::{InputEditor, theme};
use crate::app_config::{Authentication, ServiceBackend, ServiceSettings};
use crate::model_catalog::CatalogModel;
use crate::model_management::{Command, Effect, ServiceEdit, View};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::Rect,
    style::Style,
    widgets::{List, ListItem, ListState, Paragraph, Wrap},
};
pub(super) enum Action {
    Continue,
    Done,
    Exit,
    Files,
    Command(Command),
    Profile {
        service: String,
        model: CatalogModel,
        profile: Option<String>,
    },
}
enum Page {
    Services,
    Contact(Contact),
    Models(String),
    Delete(String),
}
struct Contact {
    id: Option<String>,
    version: crate::config_store::ConfigVersion,
    fields: Vec<InputEditor>,
    backend: usize,
    auth: usize,
    reference: Option<String>,
    dialect: usize,
    focus: usize,
    advanced: bool,
    original: Vec<String>,
    shared: bool,
    discard: bool,
    extra_body: serde_json::Value,
}
pub(super) struct Configuration {
    view: View,
    page: Page,
    selected: usize,
    list: ListState,
    status: String,
    visibility: std::collections::BTreeMap<String, bool>,
    exit_armed: bool,
    finishing: bool,
}
impl Configuration {
    pub fn new(view: View) -> Self {
        Self {
            view,
            page: Page::Services,
            selected: 0,
            list: ListState::default(),
            status: "按接入管理；已配置不等于测试通过".to_owned(),
            visibility: Default::default(),
            exit_armed: false,
            finishing: false,
        }
    }
    pub fn refresh(&mut self, view: View) {
        self.view = view;
    }
    pub fn receive(&mut self, view: View, result: &Result<Effect, String>) -> Option<Command> {
        self.view = view;
        match result {
            Ok(Effect::ServiceSaved(id)) => {
                self.page = Page::Models(id.clone());
                self.selected = 0;
                self.status = "接入已保存，正在获取目录；无需先填完整模型".to_owned();
                Some(Command::DiscoverService(id.clone()))
            }
            Ok(Effect::Saved) => {
                self.status = "已保存；可继续选择模型或Esc返回".to_owned();
                None
            }
            Ok(Effect::Opened) => {
                self.status = "正在获取/验证，Esc可取消".to_owned();
                None
            }
            Ok(_) => {
                self.page = Page::Services;
                self.selected = 0;
                None
            }
            Err(error) => {
                self.status = error.clone();
                if error.contains("共享")
                    && let Page::Contact(contact) = &mut self.page
                {
                    contact.shared = true;
                }
                None
            }
        }
    }
    pub fn finished(&self, result: &Result<Effect, String>) -> bool {
        self.finishing && matches!(result, Ok(Effect::Saved))
    }
    pub fn paste(&mut self, text: &str) {
        if let Page::Contact(contact) = &mut self.page
            && !matches!(contact.focus, 0 | 2 | 5)
        {
            contact.fields[contact.focus].insert(&text.replace(['\r', '\n'], ""));
        }
    }
    pub fn profile_saved(&mut self, view: View, service: String) {
        self.view = view;
        self.page = Page::Models(service);
        self.selected = 0;
        self.status = "模型已配置为可选；空格调整可见，f完成".to_owned();
    }
    fn services(&self) -> Vec<(String, String)> {
        self.view.document.as_ref().map_or(Vec::new(), |document| {
            document
                .models
                .services
                .iter()
                .map(|(id, service)| {
                    (
                        id.clone(),
                        service.display_name.clone().unwrap_or_else(|| id.clone()),
                    )
                })
                .collect()
        })
    }
    fn models(&self, service: &str) -> Vec<(CatalogModel, Option<String>, bool)> {
        let mut rows = Vec::new();
        if let Some(document) = &self.view.document {
            for (id, profile) in &document.models.profiles {
                if profile.service == service {
                    rows.push((
                        CatalogModel {
                            id: profile.model.clone(),
                            label: profile
                                .display_name
                                .clone()
                                .unwrap_or_else(|| profile.model.clone()),
                            context: Some(profile.context_window_tokens),
                            output: Some(profile.max_output_tokens),
                            effort: None,
                            context_source: "已有用户配置".to_owned(),
                            output_source: "已有用户配置".to_owned(),
                        },
                        Some(id.clone()),
                        *self.visibility.get(id).unwrap_or(&profile.visible),
                    ));
                }
            }
        }
        if let Some(catalog) = self.view.catalogs.get(service) {
            for model in &catalog.models {
                if !rows.iter().any(|(known, _, _)| known.id == model.id) {
                    rows.push((model.clone(), None, false));
                }
            }
        }
        rows
    }
    pub fn key(&mut self, key: KeyEvent) -> Action {
        if self.exit_armed {
            match key.code {
                KeyCode::Enter => return Action::Exit,
                KeyCode::Esc => self.exit_armed = false,
                _ => {}
            }
            return Action::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
        {
            if matches!(&self.page,Page::Contact(contact) if contact.dirty()) {
                self.exit_armed = true;
                self.status = "接入草稿未保存；Enter放弃退出，Esc保留".to_owned();
                return Action::Continue;
            }
            return Action::Exit;
        }
        if key.code == KeyCode::Char('c') && !matches!(self.page, Page::Contact(_)) {
            return Action::Files;
        }
        match &mut self.page {
            Page::Services => match key.code {
                KeyCode::Esc => return Action::Done,
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => {
                    self.selected = (self.selected + 1).min(self.services().len().saturating_sub(1))
                }
                KeyCode::Char('a') => {
                    self.page = Page::Contact(Contact::new(&self.view, None));
                    self.status = "接入方式→名称/认证/地址；Enter保存并获取模型，F6高级".to_owned();
                }
                KeyCode::Enter => {
                    if let Some((id, _)) = self.services().get(self.selected) {
                        self.page = Page::Models(id.clone());
                        self.selected = 0;
                    }
                }
                KeyCode::Char('e') => {
                    if let Some((id, _)) = self.services().get(self.selected) {
                        self.page = Page::Contact(Contact::new(&self.view, Some(id.clone())));
                    }
                }
                KeyCode::Char('r') => {
                    if let Some((id, _)) = self.services().get(self.selected) {
                        return Action::Command(Command::DiscoverService(id.clone()));
                    }
                }
                KeyCode::Char('d') => {
                    if let Some((id, _)) = self.services().get(self.selected) {
                        self.page = Page::Delete(id.clone());
                    }
                }
                _ => {}
            },
            Page::Contact(contact) => {
                if key.code == KeyCode::Esc {
                    if contact.dirty() && !contact.discard {
                        contact.discard = true;
                        self.status = "接入草稿未保存；再次Esc放弃，其他键继续".to_owned();
                    } else {
                        self.page = Page::Services;
                    }
                    return Action::Continue;
                }
                if key.code == KeyCode::Enter
                    || (key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('s'))
                {
                    match contact.edit() {
                        Ok(edit) => return Action::Command(Command::SaveService(Box::new(edit))),
                        Err(error) => self.status = error,
                    }
                } else {
                    contact.discard = false;
                    contact.key(key);
                }
            }
            Page::Models(id) => {
                let id = id.clone();
                let loading = self
                    .view
                    .catalogs
                    .get(&id)
                    .is_some_and(|catalog| catalog.loading);
                if key.code == KeyCode::Esc && loading {
                    return Action::Command(Command::CancelActivity);
                }
                let rows = self.models(&id);
                match key.code {
                    KeyCode::Esc => {
                        self.page = Page::Services;
                        self.selected = 0;
                    }
                    KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down => {
                        self.selected = (self.selected + 1).min(rows.len().saturating_sub(1))
                    }
                    KeyCode::Char('r') => return Action::Command(Command::DiscoverService(id)),
                    KeyCode::Char('e') => {
                        self.page = Page::Contact(Contact::new(&self.view, Some(id)))
                    }
                    KeyCode::Char('a') => {
                        return Action::Profile {
                            service: id,
                            model: CatalogModel {
                                id: String::new(),
                                label: String::new(),
                                context: None,
                                output: None,
                                effort: None,
                                context_source: "手动必填".to_owned(),
                                output_source: "手动必填".to_owned(),
                            },
                            profile: None,
                        };
                    }
                    KeyCode::Enter | KeyCode::Char(' ') => {
                        if let Some((model, profile, visible)) = rows.get(self.selected) {
                            if let Some(profile) = profile {
                                self.visibility.insert(profile.clone(), !visible);
                            } else {
                                return Action::Profile {
                                    service: id,
                                    model: model.clone(),
                                    profile: None,
                                };
                            }
                        }
                    }
                    KeyCode::Char('p') => {
                        if let Some((model, profile, _)) = rows.get(self.selected) {
                            return Action::Profile {
                                service: id,
                                model: model.clone(),
                                profile: profile.clone(),
                            };
                        }
                    }
                    KeyCode::Char('s') => {
                        if let Some((_, Some(profile), _)) = rows.get(self.selected) {
                            return Action::Command(Command::SetDefault(profile.clone()));
                        }
                        self.status = "先配置模型才能设启动默认".to_owned();
                    }
                    KeyCode::Char('t') | KeyCode::Char('g') => {
                        if let Some((_, Some(profile), _)) = rows.get(self.selected) {
                            return Action::Command(Command::StartProbe {
                                profile: profile.clone(),
                                kind: if key.code == KeyCode::Char('t') {
                                    crate::model_probe::ProbeKind::Text
                                } else {
                                    crate::model_probe::ProbeKind::Tools
                                },
                            });
                        }
                        self.status = "发现不等于可运行；先补全模型参数".to_owned();
                    }
                    KeyCode::Char('f') => {
                        self.finishing = true;
                        let profiles = rows
                            .iter()
                            .filter_map(|(_, profile, visible)| {
                                profile.as_ref().map(|profile| (profile.clone(), *visible))
                            })
                            .collect();
                        return Action::Command(Command::SetVisibility {
                            service: id,
                            profiles,
                        });
                    }
                    _ => {}
                }
            }
            Page::Delete(id) => {
                if matches!(key.code, KeyCode::Enter | KeyCode::Char('y')) {
                    return Action::Command(Command::RemoveService(id.clone()));
                }
                if key.code == KeyCode::Esc {
                    self.page = Page::Services;
                }
            }
        }
        Action::Continue
    }
    pub fn presentation(&self) -> (&'static str, u16, u16) {
        match &self.page {
            Page::Services => (
                "配置接入",
                76,
                self.services().len().saturating_add(9).clamp(12, 24) as u16,
            ),
            Page::Contact(contact) => ("接入设置", 88, if contact.advanced { 30 } else { 24 }),
            Page::Models(id) => (
                "配置可见模型",
                94,
                self.models(id)
                    .len()
                    .saturating_mul(3)
                    .saturating_add(12)
                    .clamp(16, 30) as u16,
            ),
            Page::Delete(_) => ("删除接入", 76, 12),
        }
    }
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let footer = Rect::new(
            area.x,
            area.bottom().saturating_sub(2),
            area.width,
            area.height.min(2),
        );
        let body = Rect::new(
            area.x,
            area.y,
            area.width,
            area.height.saturating_sub(footer.height),
        );
        match &self.page {
            Page::Services=>{
                let items=self.services().iter().map(|(id,label)|{
                    let count=self.view.document.as_ref().map_or(0,|document|document.models.profiles.values().filter(|profile|profile.service==*id).count());
                    ListItem::new(format!("{label} · {count}已配置模型（非测试证明）"))
                }).collect::<Vec<_>>();
                self.list.select(Some(self.selected));
                frame.render_stateful_widget(List::new(items).highlight_style(Style::default().bg(theme::SELECTED)),body,&mut self.list);
                draw_footer(frame, footer, "配置接入 · a新增 e编辑 Enter模型 r发现 d删除 c文件 Esc选择器", "a新增 Enter模型 Esc返", &self.status);
            },
            Page::Contact(contact)=>{contact.draw(frame,body);draw_footer(frame, footer, "Tab/↑↓字段 ←→选择 Enter/Ctrl+S保存并发现 F6高级 Esc返回", "Tab字段 Enter保存 Esc返", &self.status);},
            Page::Models(id)=>{
                let catalog=self.view.catalogs.get(id);
                let title=Rect::new(body.x,body.y,body.width,body.height.saturating_sub(1).min(3));
                frame.render_widget(Paragraph::new(format!("{}\n{}\n{}",self.view.document.as_ref().and_then(|document|document.models.services.get(id)).and_then(|service|service.display_name.as_deref()).unwrap_or(id),catalog.map_or("尚未发现；a手动添加".to_owned(),|catalog|format!("{}{}",catalog.source,if catalog.loading {" · 正在获取"}else{""})),catalog.and_then(|catalog|catalog.error.as_deref()).unwrap_or("目录暂缺不删除用户已配模型"))).wrap(Wrap {trim:false}),title);
                let rows=self.models(id);
                let items=rows.iter().map(|(model,profile,visible)|{let state=profile.as_ref().and_then(|id|self.view.rows.iter().find(|row|row.id==*id));let checks=state.map_or("未配置，不能测试".to_owned(),|row|format!("{}{}；问答：{}；工具：{}",if row.current{"[当前]"}else{""},if row.default{"[启动默认]"}else{""},row.text_probe.as_deref().unwrap_or("未测试"),row.tool_probe.as_deref().unwrap_or("未测试")));let text=format!("{} {} · {}{} · 窗口{} / 输出{}\n  来源：{}；{}\n  {}",if *visible{"[✓]"}else{"[ ]"},model.label,model.id,if profile.is_some(){" [已配置]"}else{" [仅发现]"},model.context.map_or("必填".to_owned(),|value|value.to_string()),model.output.map_or("必填".to_owned(),|value|value.to_string()),model.context_source,model.output_source,checks);ListItem::new(if body.height.saturating_sub(title.height) < 3 { text.lines().next().unwrap_or("").to_owned() } else { text })}).collect::<Vec<_>>();
                self.list.select(Some(self.selected));
                frame.render_stateful_widget(List::new(items).highlight_style(Style::default().bg(theme::SELECTED)),Rect::new(body.x,title.bottom(),body.width,body.height.saturating_sub(title.height)),&mut self.list);
                draw_footer(frame, footer, "Enter/空格可见 · a手动 p参数 r刷新 s启动默认 t/g测试 f保存完成 Esc接入", "Enter选 f完成 Esc返", &self.status);
            },
            Page::Delete(id)=>frame.render_widget(Paragraph::new(format!("删除接入 {id} 及其引用模型？当前模型将停止，默认引用清空，原会话保留。\nEnter确认 · Esc返回")).wrap(Wrap {trim:false}),body),
        }
    }
}
fn draw_footer(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    hints: &str,
    compact: &str,
    status: &str,
) {
    if area.height == 0 {
        return;
    }
    let hint = if area.width >= 74 { hints } else { compact };
    let text = if area.height >= 2 {
        format!("{hint}\n{status}")
    } else if !status.is_empty() {
        status.to_owned()
    } else {
        hint.to_owned()
    };
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(theme::MUTED)),
        area,
    );
}

impl Contact {
    fn new(view: &View, id: Option<String>) -> Self {
        let mut form = Self {
            id: id.clone(),
            version: view.version.clone(),
            fields: (0..7).map(|_| InputEditor::default()).collect(),
            backend: 0,
            auth: 0,
            reference: None,
            dialect: 0,
            focus: 0,
            advanced: false,
            original: Vec::new(),
            shared: false,
            discard: false,
            extra_body: serde_json::json!({}),
        };
        if let Some(service) = id
            .as_ref()
            .and_then(|id| view.document.as_ref()?.models.services.get(id))
        {
            form.extra_body = service.extra_body.clone();
            form.backend = match service.backend {
                ServiceBackend::Custom => 0,
                ServiceBackend::DeepseekSdk => 1,
                ServiceBackend::MimoApiSdk => 2,
                ServiceBackend::MimoTokenPlanSdk => 3,
            };
            form.fields[1] = service
                .display_name
                .clone()
                .unwrap_or_else(|| id.clone().unwrap())
                .into();
            form.fields[4] = service.effective_url().to_owned().into();
            form.auth = match &service.auth {
                Authentication::None => 0,
                Authentication::BearerEnv { variable } => {
                    form.fields[3] = variable.clone().into();
                    1
                }
                Authentication::LocalCredential { reference } => {
                    form.reference = Some(reference.clone());
                    2
                }
            };
            if let Some(declaration) = &service.reasoning {
                form.dialect = if declaration.dialect == codebase_agent::ReasoningDialect::Deepseek
                {
                    1
                } else {
                    2
                };
                form.fields[6] = declaration.supported_levels.join(",").into();
            }
        }
        form.original = form.values();
        form
    }
    fn values(&self) -> Vec<String> {
        let mut values = self
            .fields
            .iter()
            .map(|field| field.text.clone())
            .collect::<Vec<_>>();
        values.extend([
            self.backend.to_string(),
            self.auth.to_string(),
            self.dialect.to_string(),
        ]);
        values
    }
    fn dirty(&self) -> bool {
        self.values() != self.original
    }
    fn key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::F(6) {
            self.advanced = !self.advanced;
            self.focus = self.focus.min(if self.advanced { 6 } else { 4 });
            return;
        }
        match key.code {
            KeyCode::Tab | KeyCode::Down => {
                self.focus = (self.focus + 1).min(if self.advanced { 6 } else { 4 })
            }
            KeyCode::BackTab | KeyCode::Up => self.focus = self.focus.saturating_sub(1),
            KeyCode::Right | KeyCode::Left if matches!(self.focus, 0 | 2 | 5) => {
                let next = |value: usize, count: usize| {
                    if key.code == KeyCode::Right {
                        (value + 1) % count
                    } else {
                        (value + count - 1) % count
                    }
                };
                match self.focus {
                    0 => {
                        let old = self.backend;
                        self.backend = next(old, 4);
                        if matches!((old, self.backend), (2, 3) | (3, 2)) {
                            self.reference = None;
                            self.fields[3].clear();
                        }
                        if self.backend > 0 {
                            if matches!(self.extra_body,ref value if value==&serde_json::json!({"reasoning_effort":"none"})||value==&serde_json::json!({"thinking":{"type":"disabled"}}))
                            {
                                self.extra_body = serde_json::json!({});
                            }
                            self.fields[4] = [
                                "",
                                codebase_agent::SdkProvider::DeepSeek.endpoint(),
                                codebase_agent::SdkProvider::MimoApi.endpoint(),
                                codebase_agent::SdkProvider::MimoTokenPlan.endpoint(),
                            ][self.backend]
                                .to_owned()
                                .into();
                            if self.auth == 0 {
                                self.auth = 2;
                            }
                        }
                    }
                    2 => {
                        self.auth = next(self.auth, 3);
                        self.fields[3].clear();
                    }
                    5 => self.dialect = next(self.dialect, 3),
                    _ => {}
                }
            }
            KeyCode::Char(ch)
                if !matches!(self.focus, 0 | 2 | 5)
                    && !key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.fields[self.focus].insert(&ch.to_string())
            }
            code if !matches!(self.focus, 0 | 2 | 5) => {
                self.fields[self.focus].edit_key(code, usize::MAX)
            }
            _ => {}
        }
    }
    fn edit(&self) -> Result<ServiceEdit, String> {
        let text = |index: usize| self.fields[index].text.trim().to_owned();
        if text(1).is_empty() {
            return Err("填写用户可识别的接入名称".to_owned());
        }
        let secret = (self.auth == 2 && !self.fields[3].text.is_empty())
            .then(|| self.fields[3].text.clone());
        let auth = match self.auth {
            0 => Authentication::None,
            1 => Authentication::BearerEnv { variable: text(3) },
            _ => Authentication::LocalCredential {
                reference: self
                    .reference
                    .clone()
                    .or_else(|| secret.as_ref().map(|_| "pending-new-key".to_owned()))
                    .ok_or("录入本机key；旧key不回填，只有同一来源可留空保留")?,
            },
        };
        let reasoning = if self.backend == 0 && self.dialect > 0 {
            Some(codebase_agent::ReasoningDeclaration {
                dialect: if self.dialect == 1 {
                    codebase_agent::ReasoningDialect::Deepseek
                } else {
                    codebase_agent::ReasoningDialect::Mimo
                },
                supported_levels: text(6)
                    .split(',')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect(),
            })
        } else {
            None
        };
        Ok(ServiceEdit {
            expected_version: self.version.clone(),
            id: self.id.clone(),
            service: ServiceSettings {
                display_name: Some(text(1)),
                backend: [
                    ServiceBackend::Custom,
                    ServiceBackend::DeepseekSdk,
                    ServiceBackend::MimoApiSdk,
                    ServiceBackend::MimoTokenPlanSdk,
                ][self.backend],
                base_url: text(4),
                auth,
                extra_body: self.extra_body.clone(),
                reasoning,
            },
            secret,
            confirm_shared: self.shared,
        })
    }
    fn draw(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let labels = [
            "接入方式",
            "用户接入名称",
            "认证来源",
            "本机key（遮蔽；留空保留）/环境变量名",
            "API地址（SDK默认可覆盖）",
            "自定义Chat兼容声明",
            "明确effort low/high/max列表",
        ];
        let mut lines = Vec::new();
        let mut focus = 0;
        for (index, label) in labels
            .iter()
            .enumerate()
            .take(if self.advanced { 7 } else { 5 })
        {
            if index == self.focus {
                focus = lines.len();
            }
            let value = match index {
                0 => [
                    "custom",
                    "DeepSeek SDK",
                    "MiMo API SDK",
                    "MiMo Token Plan SDK",
                ][self.backend]
                    .to_owned(),
                2 => ["无认证", "环境变量名", "本机受保护key"][self.auth].to_owned(),
                3 if self.auth == 2 => {
                    if self.fields[3].text.is_empty() {
                        "（不回填旧密钥）".to_owned()
                    } else {
                        "•".repeat(self.fields[3].text.chars().count().min(20))
                    }
                }
                5 => ["未知/不声明", "DeepSeek映射", "MiMo映射（仅启停）"][self.dialect].to_owned(),
                _ => self.fields[index].text.clone(),
            };
            lines.extend(super::wrap_conversation(
                &format!(
                    "{}{}. {}\n{}\n",
                    if index == self.focus { "▶ " } else { "  " },
                    index + 1,
                    label,
                    value
                ),
                area.width,
            ));
        }
        let offset = focus.saturating_sub(usize::from(area.height) / 3);
        frame.render_widget(
            Paragraph::new(lines.join("\n")).scroll((offset as u16, 0)),
            area,
        );
    }
}
