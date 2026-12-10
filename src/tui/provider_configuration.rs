//! Provider setup UI. Drafts and hit regions belong here; persistence and probes do not.
pub(super) enum Action {
    Continue,
    Done,
    Exit,
    Files,
    Command(crate::model_management::Command),
}
use super::{InputEditor, theme};
use crate::app_config::{
    Authentication, ProfileSettings, ServiceBackend, ServiceSettings, VertexSettings,
};
use crate::model_management::{
    Command, DEFAULT_CONTEXT_TOKENS, DEFAULT_OUTPUT_TOKENS, Effect, ManagementError,
    ManagementErrorKind, ProviderEdit, ServiceEdit, View,
};
use clew::i18n::{LocaleSnapshot, Text, messages};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{List, ListItem, ListState, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone)]
struct Provider {
    id: Option<String>,
    label: String,
    backend: ServiceBackend,
}
enum Page {
    Providers,
    Siwc(Box<super::siwc_configuration::Configuration>),
    Form(Box<Form>),
    Profiles(String),
    Directory {
        service: String,
        form: Box<Form>,
    },
    DisconnectService {
        service: String,
        version: crate::config_store::ConfigVersion,
    },
}
pub(super) struct Configuration {
    view: View,
    page: Page,
    query: InputEditor,
    selected: usize,
    list: ListState,
    list_area: Rect,
    targets: Vec<Option<usize>>,
    rendered_targets: Vec<Option<usize>>,
    hover: Option<usize>,
    draw_area: Rect,
    status: Text,
    finished: bool,
    reload_draft: bool,
    failure_revision: Option<u64>,
    feedback_area: Rect,
    feedback_scroll: u16,
    feedback_max_scroll: u16,
}
const CUSTOM_ADDITIONAL_TOOLS: usize = 10;
const CUSTOM_TOOL_IMAGES: usize = 11;
const CUSTOM_FIELDS: [usize; 11] = [
    0,
    1,
    2,
    3,
    4,
    5,
    6,
    CUSTOM_ADDITIONAL_TOOLS,
    CUSTOM_TOOL_IMAGES,
    7,
    8,
];
const CUSTOM_PROTOCOLS: [&str; 3] = ["chat_completions", "responses", "anthropic_messages"];
const CHAT_PROTOCOL: usize = 0;
const RESPONSES_PROTOCOL: usize = 1;
const ANTHROPIC_PROTOCOL: usize = 2;

struct Form {
    service_id: Option<String>,
    profile_id: Option<String>,
    version: crate::config_store::ConfigVersion,
    service: ServiceSettings,
    profile: Option<ProfileSettings>,
    fields: Vec<InputEditor>,
    protocol: usize,
    additional_tools: bool,
    tool_images: bool,
    vertex_api_key: bool,
    focus: usize,
    original: Vec<String>,
    confirm_shared: bool,
    clear_key: bool,
    discard: bool,
    revision: u64,
    regions: Vec<(usize, Rect)>,
    input_notice: Text,
    hover: Option<usize>,
}
impl Configuration {
    pub fn new(view: View) -> Self {
        Self {
            view,
            page: Page::Providers,
            query: InputEditor::default(),
            selected: 0,
            list: ListState::default(),
            list_area: Rect::default(),
            targets: Vec::new(),
            rendered_targets: Vec::new(),
            hover: None,
            draw_area: Rect::default(),
            status: Text::default(),
            finished: false,
            reload_draft: false,
            failure_revision: None,
            feedback_area: Rect::default(),
            feedback_scroll: 0,
            feedback_max_scroll: 0,
        }
    }
    pub fn refresh(&mut self, view: View) {
        self.view = view;
        if let Page::Siwc(page) = &mut self.page {
            page.refresh(self.view.siwc.clone());
            if !self.view.siwc.running
                && let Some(registration) = &self.view.siwc.registration
                && self.view.document.as_ref().is_some_and(|document| document.models.services.values().any(|service| matches!(&service.auth, Authentication::SiwcAccount { registration: configured } if configured == registration)))
            {
                page.accept_if_unselected(registration.clone());
            }
        }
    }
    pub fn receive(&mut self, view: View, result: &Result<Effect, ManagementError>) {
        self.refresh(view);
        if self.reload_draft {
            self.reload_draft = false;
            if matches!(result, Ok(Effect::Reloaded))
                && let Page::Form(form) = &mut self.page
            {
                self.status = match form.rebase(&self.view) {
                    Ok(()) => messages::provider_reloaded().into(),
                    Err(error) => error,
                };
            }
        }
        match result {
            Ok(Effect::SiwcBound(id)) => {
                if let Page::Siwc(page) = &mut self.page {
                    let registration = self
                        .view
                        .document
                        .as_ref()
                        .and_then(|document| document.models.services.get(id))
                        .and_then(|service| match &service.auth {
                            Authentication::SiwcAccount { registration } => {
                                Some(registration.clone())
                            }
                            _ => None,
                        });
                    page.set_registration(registration);
                }
                self.status = messages::provider_bound().into();
            }
            Ok(Effect::ProviderSaved) => self.finished = true,
            Ok(Effect::Saved) => {
                self.page = Page::Providers;
                self.selected = self.selected.min(self.providers().len().saturating_sub(1));
                self.status = messages::provider_lifecycle_saved().into();
                self.feedback_scroll = 0;
            }
            Err(error) => {
                self.status = match error {
                    ManagementError::SharedConfirmation { affected } => {
                        messages::provider_shared_confirm(
                            affected.len() as u64,
                            affected.join("\n"),
                        )
                        .into()
                    }
                    _ if error.kind() == ManagementErrorKind::VersionConflict => {
                        messages::provider_version_conflict(error.message()).into()
                    }
                    _ => error.message(),
                };
                self.feedback_scroll = 0;
                self.failure_revision = match &self.page {
                    Page::Form(form) => Some(form.revision),
                    _ => None,
                };
                if matches!(error, ManagementError::SharedConfirmation { .. })
                    && let Page::Form(form) = &mut self.page
                {
                    form.confirm_shared = true;
                }
            }
            _ => {}
        }
    }
    pub fn finished(&self, _result: &Result<Effect, ManagementError>) -> bool {
        self.finished
    }
    pub fn search_focused(&self) -> bool {
        matches!(self.page, Page::Providers)
            || matches!(&self.page, Page::Form(form) if form.editable_field())
    }
    fn providers(&self) -> Vec<Provider> {
        let mut rows = Vec::new();
        let labels = self
            .view
            .document
            .as_ref()
            .map(|doc| doc.models.service_labels())
            .unwrap_or_default();
        for backend in [
            ServiceBackend::ChatgptSiwc,
            ServiceBackend::GeminiDeveloper,
            ServiceBackend::GoogleVertex,
            ServiceBackend::OpenaiSdk,
            ServiceBackend::AnthropicSdk,
            ServiceBackend::DeepseekSdk,
            ServiceBackend::MimoApiSdk,
            ServiceBackend::MimoTokenPlanSdk,
            ServiceBackend::OpencodeGo,
            ServiceBackend::KimiSdk,
            ServiceBackend::GlmSdk,
            ServiceBackend::MinimaxSdk,
        ] {
            let existing = self
                .view
                .document
                .as_ref()
                .map(|d| {
                    d.models
                        .services
                        .iter()
                        .filter(|(_, s)| s.backend == backend)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            rows.push(Provider {
                id: None,
                label: backend.label().to_owned(),
                backend,
            });
            for (id, _) in existing {
                rows.push(Provider {
                    id: Some(id.clone()),
                    label: labels[id.as_str()].clone(),
                    backend,
                });
            }
        }
        rows.push(Provider {
            id: None,
            label: "custom".to_owned(),
            backend: ServiceBackend::Custom,
        });
        if let Some(d) = &self.view.document {
            for (id, s) in &d.models.services {
                if s.backend == ServiceBackend::Custom {
                    rows.push(Provider {
                        id: Some(id.clone()),
                        label: labels[id.as_str()].clone(),
                        backend: s.backend,
                    });
                }
            }
        }
        let query = self.query.text.to_lowercase();
        rows.into_iter()
            .filter(|r| r.label.to_lowercase().contains(&query))
            .collect()
    }
    fn catalog_candidates<'a>(view: &'a View, service: &str) -> Vec<(&'a str, &'a str)> {
        let Some(catalog) = view
            .catalogs
            .get(service)
            .filter(|catalog| !catalog.loading && catalog.error.is_none())
        else {
            return Vec::new();
        };
        let configured = view
            .document
            .iter()
            .flat_map(|document| document.models.profiles.values())
            .filter(|profile| profile.service == service)
            .map(|profile| profile.model.as_str())
            .collect::<std::collections::HashSet<_>>();
        catalog
            .candidates
            .iter()
            .flatten()
            .filter(|(id, _)| !configured.contains(id.as_str()))
            .map(|(id, label)| (id.as_str(), label.as_str()))
            .collect()
    }

    fn profiles(&self, service: &str) -> Vec<(String, String)> {
        self.view
            .document
            .as_ref()
            .map(|d| {
                d.models
                    .profiles
                    .iter()
                    .filter(|(_, p)| p.service == service)
                    .map(|(id, p)| {
                        (
                            id.clone(),
                            p.display_name.clone().unwrap_or_else(|| p.model.clone()),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    fn open(&mut self) {
        if let Some(row) = self.providers().get(self.selected).cloned() {
            let profiles = row
                .id
                .as_deref()
                .map(|id| self.profiles(id))
                .unwrap_or_default();
            if row.backend == ServiceBackend::ChatgptSiwc {
                let registration = row
                    .id
                    .as_ref()
                    .and_then(|id| self.view.document.as_ref()?.models.services.get(id))
                    .and_then(|service| match &service.auth {
                        Authentication::SiwcAccount { registration } => Some(registration.clone()),
                        _ => None,
                    });
                self.page = Page::Siwc(Box::new(super::siwc_configuration::Configuration::new(
                    self.view.siwc.clone(),
                    registration,
                )));
            } else if row.backend.is_custom() && profiles.len() > 1 {
                self.page = Page::Profiles(row.id.unwrap());
                self.selected = 0;
            } else {
                self.open_form(
                    row.id,
                    row.backend,
                    row.backend
                        .is_custom()
                        .then(|| profiles.first().map(|(id, _)| id.clone()))
                        .flatten(),
                );
            }
            self.status.clear();
            self.list = ListState::default();
            self.hover = None;
        }
    }
    fn open_form(&mut self, id: Option<String>, backend: ServiceBackend, profile: Option<String>) {
        self.page = Page::Form(Box::new(Form::new(
            &self.view,
            id,
            backend,
            profile,
            next_revision(),
        )));
    }
    fn lifecycle_action(&mut self, visibility: bool) -> Action {
        let Some(row) = self.providers().get(self.selected).cloned() else {
            return Action::Continue;
        };
        let Some(id) = row.id else {
            return Action::Continue;
        };
        if visibility {
            if row.backend == ServiceBackend::ChatgptSiwc {
                return Action::Continue;
            }
            let Some(service) = self
                .view
                .document
                .as_ref()
                .and_then(|d| d.models.services.get(&id))
            else {
                return Action::Continue;
            };
            return Action::Command(Command::SetServiceVisibility {
                service: id,
                visible: !service.visible,
            });
        }
        let profiles = self.profiles(&id);
        let confirmation = messages::provider_delete_confirm(
            profiles
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            profiles.len() as u64,
        )
        .into();
        self.status = if self
            .view
            .document
            .as_ref()
            .and_then(|doc| doc.models.services.get(&id))
            .is_some_and(|service| service.auth == Authentication::GoogleAdc)
        {
            Text::Lines(vec![
                confirmation,
                messages::provider_vertex_disconnect().into(),
            ])
        } else {
            confirmation
        };
        self.feedback_scroll = 0;
        self.page = Page::DisconnectService {
            service: id,
            version: self.view.version.clone(),
        };
        Action::Continue
    }
    pub fn paste(&mut self, text: &str) {
        match &mut self.page {
            Page::Providers => {
                self.query.insert(&text.replace(['\r', '\n'], ""));
                self.selected = 0;
                self.list = ListState::default();
            }
            Page::Form(form) => form.paste(text),
            _ => {}
        }
        self.clear_modified_failure();
    }
    fn clear_modified_failure(&mut self) {
        if self.failure_revision.is_some()
            && matches!(&self.page, Page::Form(form) if Some(form.revision) != self.failure_revision)
        {
            self.failure_revision = None;
            self.status.clear();
            self.feedback_scroll = 0;
            self.feedback_max_scroll = 0;
        }
    }
    pub fn key(&mut self, key: KeyEvent) -> Action {
        if self.feedback_max_scroll > 0 && matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            self.feedback_scroll = if key.code == KeyCode::PageUp {
                self.feedback_scroll.saturating_sub(1)
            } else {
                self.feedback_scroll
                    .saturating_add(1)
                    .min(self.feedback_max_scroll)
            };
            return Action::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.code == KeyCode::Char('r')
            && matches!(self.page, Page::Form(_))
        {
            self.reload_draft = true;
            return Action::Command(Command::Reload);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
        {
            if let Page::Form(form) = &mut self.page
                && form.dirty()
                && !form.discard
            {
                form.discard = true;
                self.status = messages::provider_discard_exit().into();
                return Action::Continue;
            }
            return Action::Exit;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('o') {
            return Action::Files;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.code == KeyCode::Char('k')
            && let Page::Form(form) = &mut self.page
            && form.custom()
        {
            form.fields[2].clear();
            form.clear_key = true;
            form.changed();
            form.input_notice = messages::provider_key_cleared().into();
            self.clear_modified_failure();
            return Action::Continue;
        }
        if key.code == KeyCode::F(5)
            && let Page::Form(form) = &self.page
            && form.custom()
            && let Some(service) = form.service_id.clone()
        {
            if form.dirty() {
                self.status = messages::management_catalog_save_first().into();
                return Action::Continue;
            }
            if let Page::Form(form) = std::mem::replace(&mut self.page, Page::Providers) {
                self.page = Page::Directory {
                    service: service.clone(),
                    form,
                };
                self.selected = 0;
                self.list = ListState::default();
                self.status.clear();
                return Action::Command(Command::DiscoverService(service));
            }
        }
        self.hover = None;
        match &mut self.page {
            Page::DisconnectService { service, version } => {
                if key.code == KeyCode::Esc {
                    self.page = Page::Providers;
                    self.selected = 0;
                    self.status.clear();
                } else if key.code == KeyCode::Enter {
                    if *version != self.view.version {
                        self.page = Page::Providers;
                        self.selected = 0;
                        self.status = messages::provider_delete_changed().into();
                    } else {
                        return Action::Command(Command::DisconnectService {
                            service: service.clone(),
                        });
                    }
                }
            }
            Page::Siwc(page) => {
                if key.code == KeyCode::Esc {
                    self.page = Page::Providers;
                    self.selected = 0;
                    return Action::Command(Command::Siwc(
                        crate::siwc_management::AccountCommand::Cancel,
                    ));
                }
                if let Some(command) = page.key(key) {
                    return Action::Command(Command::Siwc(command));
                }
            }
            Page::Providers => match key.code {
                KeyCode::F(4) => return self.lifecycle_action(false),
                KeyCode::F(8) => return self.lifecycle_action(true),
                KeyCode::Esc if !self.query.text.is_empty() => {
                    self.query.clear();
                    self.selected = 0;
                }
                KeyCode::Esc => return Action::Done,
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => {
                    self.selected =
                        (self.selected + 1).min(self.providers().len().saturating_sub(1))
                }
                KeyCode::Enter => self.open(),
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.query.insert(&ch.to_string());
                    self.selected = 0;
                    self.list = ListState::default();
                }
                code => {
                    self.query.edit_key(code, usize::MAX);
                    self.selected = 0;
                }
            },
            Page::Profiles(service) => {
                let service = service.clone();
                let profiles = self.profiles(&service);
                let backend = self
                    .view
                    .document
                    .as_ref()
                    .and_then(|d| d.models.services.get(&service))
                    .map(|s| s.backend)
                    .unwrap_or(ServiceBackend::Custom);
                match key.code {
                    KeyCode::Esc => {
                        self.page = Page::Providers;
                        self.selected = 0;
                    }
                    KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down => self.selected = (self.selected + 1).min(profiles.len()),
                    KeyCode::Enter => self.open_form(
                        Some(service),
                        backend,
                        profiles.get(self.selected).map(|(id, _)| id.clone()),
                    ),
                    _ => {}
                }
            }
            Page::Directory { service, .. } => {
                let service = service.clone();
                if key.code == KeyCode::Esc {
                    if let Page::Directory { form, .. } =
                        std::mem::replace(&mut self.page, Page::Providers)
                    {
                        self.page = Page::Form(form);
                        self.status.clear();
                    }
                    return Action::Command(Command::CancelDiscovery(service));
                }
                let candidates = Self::catalog_candidates(&self.view, &service);
                match key.code {
                    KeyCode::F(5) => {
                        self.status.clear();
                        return Action::Command(Command::DiscoverService(service));
                    }
                    KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down => {
                        self.selected = (self.selected + 1).min(candidates.len().saturating_sub(1))
                    }
                    KeyCode::Enter => {
                        if let Some((model, _)) = candidates.get(self.selected) {
                            let model = (*model).to_owned();
                            let backend = self
                                .view
                                .document
                                .as_ref()
                                .and_then(|d| d.models.services.get(&service))
                                .map(|s| s.backend)
                                .unwrap_or(ServiceBackend::Custom);
                            self.open_form(Some(service), backend, None);
                            if let Page::Form(form) = &mut self.page {
                                form.fields[3] = model.into();
                                form.focus = 4;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Page::Form(form) => {
                if key.code == KeyCode::Esc {
                    if form.dirty() && !form.discard {
                        form.discard = true;
                        self.status = messages::provider_discard_back().into();
                    } else {
                        self.page = Page::Providers;
                        self.selected = 0;
                        self.status.clear();
                        return Action::Command(Command::CancelActivity);
                    }
                    return Action::Continue;
                }
                form.discard = false;
                if key.code == KeyCode::Enter
                    || (key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('s'))
                {
                    if form.custom()
                        && key.code == KeyCode::Enter
                        && (form.focus < 7
                            || matches!(form.focus, CUSTOM_ADDITIONAL_TOOLS | CUSTOM_TOOL_IMAGES))
                    {
                        form.change_focus(false);
                        return Action::Continue;
                    }
                    match form.edit() {
                        Ok(edit) => {
                            return Action::Command(
                                if form.custom() && form.focus == 7 && key.code == KeyCode::Enter {
                                    Command::ProbeProvider {
                                        edit: Box::new(edit),
                                        revision: form.revision,
                                    }
                                } else {
                                    Command::SaveProvider(Box::new(edit))
                                },
                            );
                        }
                        Err(error) => self.status = error,
                    }
                } else {
                    form.key(key);
                }
            }
        }
        self.clear_modified_failure();
        Action::Continue
    }
    pub fn mouse(&mut self, mouse: MouseEvent) -> Action {
        if let Page::Siwc(page) = &mut self.page {
            return page.mouse(mouse).map_or(Action::Continue, |command| {
                Action::Command(Command::Siwc(command))
            });
        }
        if self
            .feedback_area
            .contains((mouse.column, mouse.row).into())
            && matches!(
                mouse.kind,
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
            )
        {
            self.feedback_scroll = if mouse.kind == MouseEventKind::ScrollUp {
                self.feedback_scroll.saturating_sub(1)
            } else {
                self.feedback_scroll
                    .saturating_add(1)
                    .min(self.feedback_max_scroll)
            };
            return Action::Continue;
        }
        if let Page::Form(form) = &mut self.page {
            if matches!(
                mouse.kind,
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
            ) && form.custom()
                && self.draw_area.contains((mouse.column, mouse.row).into())
            {
                let back = mouse.kind == MouseEventKind::ScrollUp;
                if (back && form.focus != if form.name_read_only() { 1 } else { 0 })
                    || (!back && form.focus != 8)
                {
                    form.change_focus(back);
                }
                return Action::Continue;
            }
            if mouse.kind == MouseEventKind::Moved {
                form.hover = form
                    .regions
                    .iter()
                    .find(|(_, a)| a.contains((mouse.column, mouse.row).into()))
                    .map(|(index, _)| *index);
            }
            if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                && let Some((index, _)) = form
                    .regions
                    .iter()
                    .find(|(_, a)| a.contains((mouse.column, mouse.row).into()))
            {
                let index = *index;
                form.focus = index;
                if matches!(index, 9 | CUSTOM_ADDITIONAL_TOOLS | CUSTOM_TOOL_IMAGES) {
                    form.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
                }
                if matches!(index, 7 | 8) && form.custom() {
                    return self.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                }
            }
            return Action::Continue;
        }
        if !matches!(self.page, Page::Providers) {
            return Action::Continue;
        }
        let inside = self.list_area.contains((mouse.column, mouse.row).into());
        let target = if inside {
            self.targets
                .get(usize::from(mouse.row - self.list_area.y))
                .copied()
                .flatten()
        } else {
            None
        };
        match mouse.kind {
            MouseEventKind::Moved => self.hover = target,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if inside => {
                let height = usize::from(self.list_area.height);
                if height == 0 || self.rendered_targets.is_empty() {
                    return Action::Continue;
                }
                let maximum = self.rendered_targets.len().saturating_sub(height);
                let mut offset = if mouse.kind == MouseEventKind::ScrollUp {
                    self.list.offset().saturating_sub(1)
                } else {
                    (self.list.offset() + 1).min(maximum)
                };
                if !self.rendered_targets
                    [offset..(offset + height).min(self.rendered_targets.len())]
                    .iter()
                    .any(Option::is_some)
                {
                    offset = if mouse.kind == MouseEventKind::ScrollUp {
                        self.rendered_targets[..offset]
                            .iter()
                            .rposition(Option::is_some)
                            .unwrap_or(offset)
                    } else {
                        self.rendered_targets[offset..]
                            .iter()
                            .position(Option::is_some)
                            .map_or(offset, |index| (offset + index).min(maximum))
                    };
                }
                *self.list.offset_mut() = offset;
                let visible = &self.rendered_targets
                    [offset..(offset + height).min(self.rendered_targets.len())];
                if !visible.contains(&Some(self.selected))
                    && let Some(selected) = if mouse.kind == MouseEventKind::ScrollUp {
                        visible.iter().rev().find_map(|r| *r)
                    } else {
                        visible.iter().find_map(|r| *r)
                    }
                {
                    self.selected = selected;
                }
                self.targets.clear();
                self.hover = None;
            }
            MouseEventKind::Down(MouseButton::Left) if target.is_some() => {
                self.selected = target.unwrap();
                self.open();
            }
            _ => {}
        }
        Action::Continue
    }
    #[cfg(test)]
    pub fn presentation(&self) -> (String, u16, u16) {
        self.presentation_localized(&LocaleSnapshot::new("zh-Hans").unwrap())
    }
    pub fn presentation_localized(&self, locale: &LocaleSnapshot) -> (String, u16, u16) {
        match &self.page {
            Page::Providers => (
                locale.format(&messages::provider_title()),
                76,
                (self.providers().len() + 12).clamp(16, 26) as u16,
            ),
            Page::Profiles(_) => (locale.format(&messages::provider_profile_title()), 76, 20),
            Page::Directory { .. } => {
                (locale.format(&messages::management_catalog_title()), 76, 24)
            }
            Page::DisconnectService { .. } => {
                (locale.format(&messages::provider_delete_title()), 80, 22)
            }
            Page::Siwc(_) => (locale.format(&messages::provider_siwc_title()), 88, 28),
            Page::Form(form) if form.custom() => {
                (locale.format(&messages::provider_custom_title()), 88, 28)
            }
            Page::Form(form) if form.vertex() => (form.service.backend.label().to_owned(), 88, 18),
            Page::Form(_) => ("API key".to_owned(), 68, 10),
        }
    }
    #[cfg(test)]
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        self.draw_localized(frame, area, &LocaleSnapshot::new("zh-Hans").unwrap());
    }
    pub fn draw_localized(
        &mut self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        locale: &LocaleSnapshot,
    ) {
        let mut status = self.feedback_localized(locale);
        if let Some(issues) =
            super::model_management::configuration_details_localized(&self.view, locale)
        {
            if !status.is_empty() {
                status.push('\n');
            }
            status.push_str(&issues);
        }
        let status_lines = super::wrap_conversation(&status, area.width);
        let footer_height = if area.height >= 4 {
            (status_lines.len() + 1).min(usize::from((area.height / 3).max(2))) as u16
        } else {
            0
        };
        let body = Rect::new(
            area.x,
            area.y,
            area.width,
            area.height.saturating_sub(footer_height),
        );
        let footer = Rect::new(area.x, body.bottom(), area.width, footer_height);
        self.draw_area = body;
        match &mut self.page {
            Page::Siwc(page) => page.draw_localized(frame, body, locale),
            Page::Providers => {
                let header = Rect::new(
                    body.x,
                    body.y,
                    body.width,
                    if body.height >= 3 { 2 } else { 0 },
                );
                super::model_selector::draw_search_with_hint_localized(
                    frame,
                    header,
                    &self.query,
                    &locale.format(&messages::provider_search()),
                    locale,
                );
                let list_area = Rect::new(
                    body.x,
                    header.bottom(),
                    body.width,
                    body.height.saturating_sub(header.height),
                );
                let mut items = Vec::new();
                let mut targets = Vec::new();
                let mut group = None;
                let mut selected = None;
                for (index, row) in self.providers().iter().enumerate() {
                    let category = if row.backend == ServiceBackend::ChatgptSiwc {
                        locale.format(&messages::provider_accounts())
                    } else if row.backend == ServiceBackend::Custom {
                        "Custom".to_owned()
                    } else {
                        "SDK".to_owned()
                    };
                    if group.as_ref() != Some(&category) && list_area.height > 1 {
                        items.push(
                            ListItem::new(category.clone())
                                .style(Style::default().fg(theme::ACCENT)),
                        );
                        targets.push(None);
                        group = Some(category);
                    }
                    if index == self.selected {
                        selected = Some(items.len());
                    }
                    items.push(
                        ListItem::new(Line::from(vec![
                            Span::raw(if row.id.is_none() {
                                format!(
                                    "  {}",
                                    locale.format(&messages::management_add_connection(&row.label))
                                )
                            } else {
                                format!("  {}", row.label)
                            }),
                            Span::styled(
                                {
                                    let service = row.id.as_ref().and_then(|id| {
                                        self.view.document.as_ref()?.models.services.get(id)
                                    });
                                    match service {
                                        Some(service)
                                            if service.backend != ServiceBackend::Custom
                                                && matches!(service.auth, Authentication::None) =>
                                        {
                                            String::new()
                                        }
                                        Some(_) => "  ✓".to_owned(),
                                        None => String::new(),
                                    }
                                },
                                Style::default().fg(theme::SUCCESS),
                            ),
                            Span::styled(
                                {
                                    if row
                                        .id
                                        .as_ref()
                                        .and_then(|id| {
                                            self.view.document.as_ref()?.models.services.get(id)
                                        })
                                        .is_some_and(|service| !service.visible)
                                    {
                                        format!("  {}", locale.format(&messages::provider_hidden()))
                                    } else {
                                        String::new()
                                    }
                                },
                                Style::default().fg(theme::MUTED),
                            ),
                        ]))
                        .style(if self.hover == Some(index) {
                            Style::default().bg(theme::SELECTED)
                        } else {
                            Style::default()
                        }),
                    );
                    targets.push(Some(index));
                }
                if items.is_empty() {
                    items.push(ListItem::new(locale.format(&messages::provider_no_match())));
                }
                self.list.select(selected);
                frame.render_stateful_widget(
                    List::new(items).highlight_style(Style::default().bg(theme::SELECTED)),
                    list_area,
                    &mut self.list,
                );
                self.list_area = list_area;
                self.rendered_targets = targets;
                self.targets = self
                    .rendered_targets
                    .iter()
                    .copied()
                    .skip(self.list.offset())
                    .take(list_area.height as usize)
                    .collect();
            }
            Page::Profiles(service) => {
                let service = service.clone();
                let mut labels = self
                    .profiles(&service)
                    .into_iter()
                    .map(|(_, label)| label)
                    .collect::<Vec<_>>();
                labels.push(locale.format(&messages::provider_add_model()));
                self.list.select(Some(self.selected));
                frame.render_stateful_widget(
                    List::new(labels).highlight_style(Style::default().bg(theme::SELECTED)),
                    body,
                    &mut self.list,
                );
            }
            Page::Directory { service, .. } => {
                let candidates = Self::catalog_candidates(&self.view, service);
                if candidates.is_empty() {
                    let notice = self
                        .view
                        .catalogs
                        .get(service)
                        .map(|catalog| {
                            if catalog.loading {
                                locale.format(&messages::management_catalog_loading())
                            } else if let Some(error) = &catalog.error {
                                locale.text(error)
                            } else {
                                locale.format(&messages::management_catalog_no_candidates())
                            }
                        })
                        .unwrap_or_else(|| {
                            locale.format(&messages::management_catalog_no_candidates())
                        });
                    frame.render_widget(Paragraph::new(notice), body);
                } else {
                    self.selected = self.selected.min(candidates.len() - 1);
                    self.list.select(Some(self.selected));
                    let rows = candidates.into_iter().map(|(id, label)| {
                        if label == id {
                            id.to_owned()
                        } else {
                            format!("{label} · {id}")
                        }
                    });
                    frame.render_stateful_widget(
                        List::new(rows).highlight_style(Style::default().bg(theme::SELECTED)),
                        body,
                        &mut self.list,
                    );
                }
            }
            Page::Form(form) => form.draw_localized(frame, body, locale),
            Page::DisconnectService { service, .. } => {
                let name = self
                    .view
                    .document
                    .as_ref()
                    .and_then(|d| d.models.services.get(service))
                    .and_then(|s| s.display_name.as_deref())
                    .unwrap_or(service);
                frame.render_widget(
                    Paragraph::new(name.to_owned()).style(Style::default().fg(theme::TEXT)),
                    body,
                );
            }
        }
        let hints = match &self.page {
            Page::Providers => locale.format(&messages::provider_hint()),
            Page::DisconnectService { .. } => locale.format(&messages::provider_delete_hint()),
            Page::Siwc(_) => locale.format(&messages::provider_siwc_hint()),
            Page::Directory { .. } => locale.format(&messages::management_catalog_hint()),
            Page::Form(form) if form.custom() && form.service_id.is_some() => {
                locale.format(&messages::management_custom_edit_hint())
            }
            Page::Form(form) if form.custom() => locale.format(&messages::provider_custom_hint()),
            Page::Form(form) if form.vertex() => locale.format(&messages::provider_vertex_hint()),
            Page::Form(_) => locale.format(&messages::provider_submit_hint()),
            _ => locale.format(&messages::provider_edit_hint()),
        };
        self.feedback_area = Rect::new(
            footer.x,
            footer.y.saturating_add(1),
            footer.width,
            footer.height.saturating_sub(1),
        );
        self.feedback_max_scroll = status_lines
            .len()
            .saturating_sub(usize::from(self.feedback_area.height))
            .min(usize::from(u16::MAX)) as u16;
        self.feedback_scroll = self.feedback_scroll.min(self.feedback_max_scroll);
        let hints = if self.feedback_max_scroll > 0 {
            locale.format(&messages::provider_scroll_feedback(hints))
        } else {
            hints.to_owned()
        };
        let hint_color = if matches!(&self.page, Page::Form(form) if form.custom()) {
            theme::TEXT
        } else {
            theme::MUTED
        };
        frame.render_widget(
            Paragraph::new(hints).style(Style::default().fg(hint_color)),
            Rect::new(footer.x, footer.y, footer.width, footer.height.min(1)),
        );
        frame.render_widget(
            Paragraph::new(status_lines.join("\n"))
                .style(Style::default().fg(theme::MUTED))
                .scroll((self.feedback_scroll, 0)),
            self.feedback_area,
        );
    }
    #[cfg(test)]
    fn feedback(&self) -> String {
        self.feedback_localized(&LocaleSnapshot::new("zh-Hans").unwrap())
    }
    fn feedback_localized(&self, locale: &LocaleSnapshot) -> String {
        if let Page::Form(form) = &self.page {
            if self.failure_revision == Some(form.revision) {
                return locale.text(&self.status);
            }
            if !form.input_notice.is_empty() {
                return locale.text(&form.input_notice);
            }
            if let Some(probe) = self
                .view
                .draft_probe
                .as_ref()
                .filter(|p| p.revision == form.revision)
            {
                return probe.result.as_ref().map_or_else(
                    || {
                        if probe.running {
                            locale.format(&messages::provider_probing())
                        } else {
                            String::new()
                        }
                    },
                    |result| locale.text(result),
                );
            }
            let name = form.fields[0].text.trim();
            if !form.name_read_only()
                && !name.is_empty()
                && self.view.document.as_ref().is_some_and(|doc| {
                    doc.models.services.iter().any(|(id, service)| {
                        Some(id) != form.service_id.as_ref()
                            && service.display_name.as_deref() == Some(name)
                    })
                })
            {
                return locale.format(&messages::management_duplicate_name());
            }
        }
        locale.text(&self.status)
    }
}
impl Form {
    fn new(
        view: &View,
        id: Option<String>,
        backend: ServiceBackend,
        profile_id: Option<String>,
        revision: u64,
    ) -> Self {
        let service = id
            .as_ref()
            .and_then(|id| view.document.as_ref()?.models.services.get(id))
            .cloned()
            .unwrap_or(ServiceSettings {
                additional_tools: false,
                visible: true,
                display_name: Some(backend.label().to_owned()),
                backend,
                base_url: String::new(),
                auth: Authentication::None,
                extra_body: serde_json::json!({}),
                reasoning: None,
                vertex: None,
            });
        let profile = profile_id
            .as_ref()
            .and_then(|id| view.document.as_ref()?.models.profiles.get(id))
            .cloned();
        let mut fields = (0..9).map(|_| InputEditor::default()).collect::<Vec<_>>();
        if let Some(id) = id.as_deref() {
            fields[0] = service
                .display_name
                .clone()
                .or_else(|| {
                    view.document
                        .as_ref()
                        .and_then(|doc| doc.models.service_labels().remove(id))
                })
                .unwrap_or_default()
                .into();
        }
        fields[1] = service.base_url.clone().into();
        fields[7] = service
            .vertex
            .as_ref()
            .map(|v| v.project.clone())
            .unwrap_or_default()
            .into();
        fields[8] = service
            .vertex
            .as_ref()
            .map(|v| v.location.clone())
            .unwrap_or_else(|| "global".into())
            .into();
        let protocol = profile
            .as_ref()
            .and_then(|p| CUSTOM_PROTOCOLS.iter().position(|&kind| p.protocol == kind))
            .unwrap_or(CHAT_PROTOCOL);
        let tool_images =
            protocol != CHAT_PROTOCOL && profile.as_ref().is_some_and(|p| p.tool_image_input);
        if let Some(p) = &profile {
            fields[3] = p.model.clone().into();
            fields[5] = p.context_window_tokens.to_string().into();
            fields[6] = p.max_output_tokens.to_string().into();
        }
        let service_created = id.is_none();
        let vertex_api_key = backend == ServiceBackend::GoogleVertex
            && matches!(
                service.auth,
                Authentication::LocalCredential { .. } | Authentication::BearerEnv { .. }
            );
        let mut form = Self {
            service_id: id,
            profile_id,
            version: view.version.clone(),
            additional_tools: backend == ServiceBackend::Custom && service.additional_tools,
            tool_images,
            service,
            profile,
            fields,
            protocol,
            vertex_api_key,
            focus: if backend == ServiceBackend::Custom {
                if service_created { 0 } else { 1 }
            } else if backend == ServiceBackend::GoogleVertex {
                if service_created {
                    9
                } else if vertex_api_key {
                    2
                } else {
                    0
                }
            } else {
                2
            },
            original: Vec::new(),
            confirm_shared: false,
            clear_key: false,
            discard: false,
            revision,
            regions: Vec::new(),
            input_notice: Text::default(),
            hover: None,
        };
        form.original = form.values();
        form
    }
    fn vertex(&self) -> bool {
        self.service.backend == ServiceBackend::GoogleVertex
    }
    fn vertex_fields(&self) -> &[usize] {
        match (self.service_id.is_none(), self.vertex_api_key) {
            (true, false) => &[9, 0, 7, 8],
            (false, false) => &[0, 7, 8],
            (true, true) => &[9, 2, 0],
            (false, true) => &[2, 0],
        }
    }
    fn custom(&self) -> bool {
        self.service.backend == ServiceBackend::Custom
    }
    fn shows_additional_tools(&self) -> bool {
        self.custom() && self.protocol != ANTHROPIC_PROTOCOL
    }

    fn shows_tool_images(&self) -> bool {
        self.custom() && self.protocol != CHAT_PROTOCOL && !self.fields[3].text.trim().is_empty()
    }

    fn custom_focusable(&self, index: usize) -> bool {
        match index {
            0 => !self.name_read_only(),
            CUSTOM_ADDITIONAL_TOOLS => self.shows_additional_tools(),
            CUSTOM_TOOL_IMAGES => self.shows_tool_images(),
            _ => true,
        }
    }

    fn values(&self) -> Vec<String> {
        let mut values = self
            .fields
            .iter()
            .map(|f| f.text.clone())
            .collect::<Vec<_>>();
        values.push(self.clear_key.to_string());
        values.push(self.vertex_api_key.to_string());
        values.push(self.additional_tools.to_string());
        values.push(self.tool_images.to_string());
        values.push(self.protocol.to_string());
        values
    }
    fn dirty(&self) -> bool {
        self.original != self.values()
    }
    fn rebase(&mut self, view: &View) -> Result<(), Text> {
        let document = view
            .document
            .as_ref()
            .ok_or_else(|| Text::from(messages::provider_config_unread()))?;
        if let Some(id) = &self.service_id {
            let service = document
                .models
                .services
                .get(id)
                .ok_or_else(|| Text::from(messages::provider_service_deleted()))?;
            if service.backend != self.service.backend
                || (self.vertex()
                    && matches!(service.auth, Authentication::GoogleAdc)
                        != matches!(self.service.auth, Authentication::GoogleAdc))
            {
                return Err(messages::provider_type_changed().into());
            }
        }
        if self
            .profile_id
            .as_ref()
            .is_some_and(|id| !document.models.profiles.contains_key(id))
        {
            return Err(messages::provider_model_deleted().into());
        }
        let mut latest = Self::new(
            view,
            self.service_id.clone(),
            self.service.backend,
            self.profile_id.clone(),
            next_revision(),
        );
        let draft_endpoint = self.fields[1].text.clone();
        let draft_model = self.fields[3].text.clone();
        let old_len = self.original.len();
        let edited_endpoint = draft_endpoint != self.original[1];
        let edited_model = draft_model != self.original[3];
        let edited_protocol = self.protocol.to_string() != self.original[old_len - 1];
        let edited_target = edited_endpoint || edited_model || edited_protocol;
        let edited_tool_images = self.tool_images.to_string() != self.original[old_len - 2]
            || (edited_target && self.tool_images);
        if edited_target && self.custom() {
            latest.tool_images = false;
        }
        for index in 0..self.fields.len() {
            if self.fields[index].text != self.original[index] {
                latest.fields[index] = std::mem::take(&mut self.fields[index]);
            }
        }
        let old_additional = &self.original[old_len - 3];
        if self.custom()
            && latest.fields[1].text == draft_endpoint
            && (self.additional_tools.to_string() != *old_additional || edited_endpoint)
        {
            latest.additional_tools = self.additional_tools;
        }
        if edited_protocol {
            latest.protocol = self.protocol;
        }
        if edited_tool_images
            && latest.shows_tool_images()
            && latest.fields[1].text == draft_endpoint
            && latest.fields[3].text == draft_model
            && latest.protocol == self.protocol
        {
            latest.tool_images = self.tool_images;
        }
        if self.service_id.is_none() {
            latest.vertex_api_key = self.vertex_api_key;
        }
        latest.clear_key = self.clear_key;
        latest.focus = self.focus;
        if latest.custom() && !latest.custom_focusable(latest.focus) {
            latest.focus = 4;
        }
        *self = latest;
        Ok(())
    }
    fn name_read_only(&self) -> bool {
        self.custom() && self.service_id.is_some()
    }
    fn editable_field(&self) -> bool {
        if self.vertex() {
            self.focus != 9 && self.vertex_fields().contains(&self.focus)
        } else {
            self.focus < 7 && self.focus != 4 && !(self.focus == 0 && self.name_read_only())
        }
    }
    fn change_focus(&mut self, back: bool) {
        if self.vertex() {
            let fields = self.vertex_fields();
            let at = fields
                .iter()
                .position(|index| *index == self.focus)
                .unwrap_or(0);
            self.focus = fields[(at + if back { fields.len() - 1 } else { 1 }) % fields.len()];
        } else if !self.custom() {
            self.focus = if self.focus == 2 { 0 } else { 2 };
        } else {
            let len = CUSTOM_FIELDS.len();
            let mut at = CUSTOM_FIELDS
                .iter()
                .position(|index| *index == self.focus)
                .unwrap_or(0);
            loop {
                at = (at + if back { len - 1 } else { 1 }) % len;
                if self.custom_focusable(CUSTOM_FIELDS[at]) {
                    self.focus = CUSTOM_FIELDS[at];
                    break;
                }
            }
        }
    }
    fn paste(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if !self.editable_field() {
            return;
        }
        let before = self.fields[self.focus].text.clone();
        if matches!(self.focus, 5 | 6) {
            // Reject invalid paste as a whole: silently stripping a minus sign or suffix
            // would change the value the user actually entered.
            if !text.bytes().all(|b| b.is_ascii_digit()) {
                self.input_notice = messages::provider_digits_notice().into();
                return;
            }
            self.fields[self.focus].insert(text);
        } else {
            self.fields[self.focus].insert(&text.replace(['\r', '\n'], ""));
        }
        self.input_notice.clear();
        if before != self.fields[self.focus].text {
            if self.custom() && self.focus == 1 {
                self.additional_tools = false;
            }
            if self.custom() && matches!(self.focus, 1 | 3) {
                self.tool_images = false;
            }
            self.changed();
        }
    }
    fn key(&mut self, key: KeyEvent) {
        self.hover = None;
        let before = self.values();
        match key.code {
            KeyCode::Tab | KeyCode::Down => self.change_focus(false),
            KeyCode::BackTab | KeyCode::Up => self.change_focus(true),
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
                if self.focus == 9 && self.vertex() && self.service_id.is_none() =>
            {
                self.vertex_api_key = !self.vertex_api_key;
                self.fields[2].clear();
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
                if self.shows_additional_tools() && self.focus == CUSTOM_ADDITIONAL_TOOLS =>
            {
                self.additional_tools = !self.additional_tools;
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
                if self.shows_tool_images() && self.focus == CUSTOM_TOOL_IMAGES =>
            {
                self.tool_images = !self.tool_images;
            }
            KeyCode::Left | KeyCode::Right if self.custom() && self.focus == 4 => {
                let count = CUSTOM_PROTOCOLS.len();
                self.protocol = (self.protocol
                    + if key.code == KeyCode::Left {
                        count - 1
                    } else {
                        1
                    })
                    % count;
                self.tool_images = false;
            }
            KeyCode::Char(ch)
                if self.editable_field() && !key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                if !matches!(self.focus, 5 | 6) || ch.is_ascii_digit() {
                    self.fields[self.focus].insert(&ch.to_string());
                }
            }
            code if self.editable_field() => self.fields[self.focus].edit_key(code, usize::MAX),
            _ => {}
        }
        if before != self.values() {
            if self.custom() {
                if before[1] != self.fields[1].text {
                    self.additional_tools = false;
                    self.tool_images = false;
                }
                if before[3] != self.fields[3].text {
                    self.tool_images = false;
                }
            }
            self.changed();
        }
    }
    fn changed(&mut self) {
        self.input_notice.clear();
        self.confirm_shared = false;
        self.revision = next_revision();
    }
    fn edit(&self) -> Result<ProviderEdit, Text> {
        let mut service = self.service.clone();
        let secret = ((!self.vertex() || self.vertex_api_key) && !self.fields[2].text.is_empty())
            .then(|| self.fields[2].text.clone());
        if self.vertex() && !self.vertex_api_key {
            let project = self.fields[7].text.trim();
            let location = self.fields[8].text.trim();
            if project.is_empty() || location.is_empty() {
                return Err(messages::provider_vertex_required().into());
            }
            service.auth = Authentication::GoogleAdc;
            service.vertex = Some(VertexSettings {
                project: project.into(),
                location: location.into(),
            });
        } else if secret.is_some() {
            service.auth = Authentication::LocalCredential {
                reference: "pending-new-key".to_owned(),
            };
        } else if self.custom() && self.clear_key {
            service.auth = Authentication::None;
        } else if !self.custom() && matches!(service.auth, Authentication::None) {
            return Err(messages::provider_key_required().into());
        }
        if self.vertex_api_key {
            service.vertex = None;
        }
        // Empty input retains a saved binding unless Custom explicitly requests
        // its removal. A variable name is never interpreted as a new API key.
        let model = if self.custom() {
            let text = |i: usize| self.fields[i].text.trim().to_owned();
            if self.service_id.is_none() && text(0).is_empty() {
                return Err(messages::provider_name_required().into());
            }
            if self.service_id.is_none() {
                service.display_name = Some(text(0));
            }
            service.base_url = text(1);
            service.additional_tools = self.additional_tools;
            if self.profile_id.is_none() && text(3).is_empty() {
                return Ok(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: self.version.clone(),
                        id: self.service_id.clone(),
                        service,
                        secret,
                        confirm_shared: self.confirm_shared,
                    },
                    model: None,
                });
            }
            if text(3).is_empty() {
                return Err(messages::provider_model_required().into());
            }
            let number = |i: usize, default: u64| -> Result<u64, Text> {
                let raw = &self.fields[i].text;
                if raw.is_empty() {
                    return Ok(default);
                }
                if !raw.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(messages::provider_digits_required().into());
                }
                raw.parse::<u64>()
                    .map_err(|_| messages::provider_number_large().into())
            };
            let context = number(5, DEFAULT_CONTEXT_TOKENS)?;
            let output = number(6, DEFAULT_OUTPUT_TOKENS)?;
            if output == 0 || context <= output {
                return Err(messages::provider_context_invalid().into());
            }
            let mut profile = self.profile.clone().unwrap_or(ProfileSettings {
                image_input: Default::default(),
                tool_image_input: false,
                visible: true,
                display_name: Some(text(3)),
                service: String::new(),
                model: String::new(),
                protocol: "chat_completions".to_owned(),
                reasoning: if self.protocol == CHAT_PROTOCOL {
                    clew::ReasoningPolicy::Off
                } else {
                    clew::ReasoningPolicy::ServiceDefault
                },
                responses_reasoning_levels: Vec::new(),
                context_mode: crate::app_config::BudgetMode::Manual,
                compact_threshold_mode: crate::app_config::BudgetMode::Manual,
                automatic_context_scope: None,
                automatic_context_origin: Default::default(),
                context_window_tokens: context,
                max_output_tokens: output,
                output_reserve_tokens: output,
                compact_threshold_tokens: threshold(context - output),
                connect_timeout_seconds: 15,
                read_timeout_seconds: 300,
                wait_notice_seconds: 30,
                request_deadline_seconds: 300,
            });
            let protocol = CUSTOM_PROTOCOLS[self.protocol];
            let protocol_changed = self
                .profile
                .as_ref()
                .is_some_and(|old| old.protocol != protocol);
            profile.model = text(3);
            profile.protocol = protocol.to_owned();
            profile.tool_image_input = self.shows_tool_images() && self.tool_images;
            if self.protocol == ANTHROPIC_PROTOCOL
                || (protocol_changed && self.protocol != RESPONSES_PROTOCOL)
            {
                profile.responses_reasoning_levels.clear();
            }
            if protocol_changed {
                profile.reasoning = if self.protocol == CHAT_PROTOCOL {
                    clew::ReasoningPolicy::Off
                } else if self.protocol == ANTHROPIC_PROTOCOL
                    || self
                        .profile
                        .as_ref()
                        .is_some_and(|old| old.protocol == "anthropic_messages")
                {
                    // Previous provider-specific effort is not evidence for this codec.
                    clew::ReasoningPolicy::ServiceDefault
                } else {
                    profile.reasoning
                };
            }
            if profile.context_window_tokens != context || profile.max_output_tokens != output {
                // Preserve explicit advanced values while they remain valid. Only
                // adjust dependent budgets that the new basic capacities invalidate.
                if profile.output_reserve_tokens < output {
                    profile.output_reserve_tokens = output;
                }
                if profile.output_reserve_tokens >= context {
                    return Err(messages::provider_reserve_invalid().into());
                }
                if profile.compact_threshold_tokens > context - profile.output_reserve_tokens {
                    profile.compact_threshold_tokens =
                        threshold(context - profile.output_reserve_tokens);
                }
            }
            if profile.context_window_tokens != context {
                profile.context_mode = crate::app_config::BudgetMode::Manual;
                profile.automatic_context_scope = None;
                profile.automatic_context_origin = Default::default();
            }
            if profile.compact_threshold_mode == crate::app_config::BudgetMode::Auto {
                profile.compact_threshold_tokens =
                    threshold(context - profile.output_reserve_tokens);
            }
            profile.context_window_tokens = context;
            profile.max_output_tokens = output;
            Some((self.profile_id.clone(), profile))
        } else {
            let name = self.fields[0].text.trim();
            if !name.is_empty() && self.fields[0].text != self.original[0] {
                service.display_name = Some(name.to_owned());
            }
            None
        };
        Ok(ProviderEdit {
            service: ServiceEdit {
                expected_version: self.version.clone(),
                id: self.service_id.clone(),
                service,
                secret,
                confirm_shared: self.confirm_shared,
            },
            model,
        })
    }
    fn draw_localized(
        &mut self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        locale: &LocaleSnapshot,
    ) {
        self.regions.clear();
        if area.width == 0 || area.height == 0 {
            return;
        }
        if self.vertex() {
            let fields = self.vertex_fields().to_vec();
            let focus_at = fields
                .iter()
                .position(|index| *index == self.focus)
                .unwrap_or(0);
            let offset =
                (focus_at * 2 + 1).saturating_sub(usize::from(area.height).saturating_sub(1));
            for (at, index) in fields.iter().copied().enumerate() {
                let label = match index {
                    0 => locale.format(&messages::provider_name()),
                    2 => "API key".into(),
                    7 => locale.format(&messages::provider_vertex_project()),
                    8 => locale.format(&messages::provider_vertex_location()),
                    9 => locale.format(&messages::provider_vertex_auth()),
                    _ => unreachable!(),
                };
                let row = at * 2;
                if row >= offset && row - offset < area.height as usize {
                    frame.render_widget(
                        Paragraph::new(label).style(Style::default().fg(theme::TEXT)),
                        Rect::new(area.x, area.y + (row - offset) as u16, area.width, 1),
                    );
                }
                if row + 1 >= offset && row + 1 - offset < area.height as usize {
                    let input =
                        Rect::new(area.x, area.y + (row + 1 - offset) as u16, area.width, 1);
                    self.regions.push((index, input));
                    if index == 9 {
                        frame.render_widget(
                            Paragraph::new(locale.format(&if self.vertex_api_key {
                                messages::provider_vertex_auth_key()
                            } else {
                                messages::provider_vertex_auth_adc()
                            }))
                            .style(if self.focus == 9 {
                                Style::default().bg(theme::SELECTED)
                            } else {
                                Style::default()
                            }),
                            input,
                        );
                    } else {
                        self.draw_input(frame, input, index, "", index == 2);
                    }
                }
            }
            let line = fields.len() * 2;
            if line >= offset && line - offset < area.height as usize {
                frame.render_widget(
                    Paragraph::new(locale.format(&if self.vertex_api_key {
                        messages::provider_vertex_key_local_save()
                    } else {
                        messages::provider_vertex_local_save()
                    }))
                    .style(Style::default().fg(theme::MUTED)),
                    Rect::new(area.x, area.y + (line - offset) as u16, area.width, 1),
                );
            }
            return;
        }
        if !self.custom() {
            if area.height == 1 {
                let index = self.focus;
                let input = Rect::new(area.x, area.y, area.width, 1);
                self.regions.push((index, input));
                let label = if index == 2 {
                    "API key".to_owned()
                } else {
                    locale.format(&messages::provider_name())
                };
                self.draw_input(frame, input, index, &label, index == 2);
            } else {
                let key = Rect::new(area.x, area.y, area.width, 1);
                let name = Rect::new(area.x, area.y + 1, area.width, 1);
                self.regions.extend([(2, key), (0, name)]);
                self.draw_input(frame, key, 2, "API key", true);
                self.draw_input(
                    frame,
                    name,
                    0,
                    &locale.format(&messages::provider_name()),
                    false,
                );
            }
            return;
        }
        let labels = [
            locale.format(&messages::provider_name()),
            locale.format(&messages::provider_api_url()),
            locale.format(&messages::provider_api_key()),
            locale.format(&messages::provider_model_id()),
            locale.format(&messages::provider_protocol()),
            locale.format(&messages::provider_context()),
            locale.format(&messages::provider_output()),
        ];
        // Each field has one label row and one input row. Scrolling follows focus
        // in small terminals so the active field and cursor remain visible.
        let field_row = |index: usize| index * 3 - usize::from(index == 6);
        let additional_row = self.shows_additional_tools().then_some(19);
        let tool_images_row = self
            .shows_tool_images()
            .then_some(19 + usize::from(additional_row.is_some()) * 2);
        let button_row = 19
            + 2 * (usize::from(additional_row.is_some()) + usize::from(tool_images_row.is_some()));
        let logical_focus = match self.focus {
            0..=6 => field_row(self.focus) + 1,
            CUSTOM_ADDITIONAL_TOOLS => additional_row.unwrap_or(button_row) + 1,
            CUSTOM_TOOL_IMAGES => tool_images_row.unwrap_or(button_row) + 1,
            _ => button_row,
        };
        let offset = logical_focus.saturating_sub(usize::from(area.height).saturating_sub(1));
        for (index, label) in labels.iter().enumerate() {
            let line = field_row(index);
            if line >= offset && line - offset < area.height as usize {
                frame.render_widget(
                    Paragraph::new(label.as_str()).style(Style::default().fg(theme::TEXT)),
                    Rect::new(area.x, area.y + (line - offset) as u16, area.width, 1),
                );
            }
            let line = line + 1;
            if line < offset || line - offset >= area.height as usize {
                continue;
            }
            let input = Rect::new(area.x, area.y + (line - offset) as u16, area.width, 1);
            if index != 0 || !self.name_read_only() {
                self.regions.push((index, input));
            }
            if index == 4 {
                frame.render_widget(
                    Paragraph::new(locale.format(&match self.protocol {
                        CHAT_PROTOCOL => messages::provider_protocol_chat(),
                        RESPONSES_PROTOCOL => messages::provider_protocol_responses(),
                        ANTHROPIC_PROTOCOL => messages::provider_protocol_anthropic(),
                        _ => unreachable!("Custom protocol index"),
                    }))
                    .style(if self.focus == 4 {
                        Style::default().bg(theme::SELECTED)
                    } else {
                        Style::default()
                    }),
                    input,
                );
            } else {
                let placeholder = match index {
                    5 => locale.format(&messages::provider_default_context()),
                    6 => locale.format(&messages::provider_default_output()),
                    2 => "API key".to_owned(),
                    _ => String::new(),
                };
                self.draw_input(frame, input, index, &placeholder, index == 2);
            }
        }
        for (start, focus, enabled, label, hint) in [
            (
                additional_row,
                CUSTOM_ADDITIONAL_TOOLS,
                self.additional_tools,
                messages::provider_additional_tools(),
                messages::provider_additional_tools_hint(),
            ),
            (
                tool_images_row,
                CUSTOM_TOOL_IMAGES,
                self.tool_images,
                messages::provider_tool_images(),
                messages::provider_tool_images_hint(),
            ),
        ] {
            let Some(start) = start else { continue };
            for line in [start, start + 1] {
                if line < offset || line - offset >= area.height as usize {
                    continue;
                }
                let row = Rect::new(area.x, area.y + (line - offset) as u16, area.width, 1);
                let (label, style) = if line == start {
                    self.regions.push((focus, row));
                    (
                        format!(
                            "{} {}",
                            if enabled { "[x]" } else { "[ ]" },
                            locale.format(&label)
                        ),
                        if self.focus == focus || self.hover == Some(focus) {
                            Style::default().bg(theme::SELECTED)
                        } else {
                            Style::default()
                        },
                    )
                } else {
                    (locale.format(&hint), Style::default().fg(theme::TEXT))
                };
                frame.render_widget(Paragraph::new(label).style(style), row);
            }
        }
        if button_row >= offset && button_row - offset < area.height as usize {
            let y = area.y + (button_row - offset) as u16;
            let width = area.width.min(16);
            let test = Rect::new(area.x, y, width, 1);
            let save = Rect::new(area.x + width, y, area.width.saturating_sub(width), 1);
            self.regions.extend([(7, test), (8, save)]);
            frame.render_widget(
                Paragraph::new(locale.format(&messages::provider_test())).style(
                    if self.focus == 7 || self.hover == Some(7) {
                        Style::default().fg(theme::TEXT).bg(theme::SELECTED)
                    } else {
                        Style::default().fg(theme::TEXT)
                    },
                ),
                test,
            );
            frame.render_widget(
                Paragraph::new(locale.format(&messages::provider_save())).style(
                    if self.focus == 8 || self.hover == Some(8) {
                        Style::default().fg(theme::TEXT).bg(theme::SELECTED)
                    } else {
                        Style::default().fg(theme::TEXT)
                    },
                ),
                save,
            );
        }
    }
    fn draw_input(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        index: usize,
        placeholder: &str,
        secret: bool,
    ) {
        let field = &self.fields[index];
        let text = if field.text.is_empty() {
            placeholder.to_owned()
        } else if secret {
            "•".repeat(field.text.chars().count())
        } else {
            field.text.clone()
        };
        let cursor = if secret {
            field.text[..field.cursor_byte].chars().count()
        } else {
            field.text[..field.cursor_byte].width()
        };
        let minimum = cursor.saturating_sub(area.width.saturating_sub(1) as usize);
        let mut start = 0;
        let mut byte = 0;
        if !field.text.is_empty() {
            for (offset, ch) in text.char_indices() {
                if start >= minimum {
                    break;
                }
                start += UnicodeWidthChar::width(ch).unwrap_or(0);
                byte = offset + ch.len_utf8();
            }
        }
        let displayed = &text[byte..];
        frame.render_widget(
            Paragraph::new(displayed).style(Style::default().fg(if field.text.is_empty() {
                theme::MUTED
            } else {
                theme::TEXT
            })),
            area,
        );
        if self.focus == index {
            frame.set_cursor_position((
                area.x + (cursor - start).min(area.width.saturating_sub(1) as usize) as u16,
                area.y,
            ));
        }
    }
}
fn threshold(budget: u64) -> u64 {
    budget / 5 * 4 + budget % 5 * 4 / 5
}
#[cfg(test)]
mod tests {
    use super::*;
    fn view() -> View {
        let path = std::env::temp_dir().join(crate::new_runtime_id("provider-ui"));
        std::fs::write(&path, include_str!("../../config.example.json")).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load().unwrap();
        let view = crate::model_management::ModelManagement::new(store, snapshot).view();
        std::fs::remove_file(path).unwrap();
        view
    }
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn draw(
        config: &mut Configuration,
        width: u16,
        height: u16,
    ) -> ratatui::Terminal<ratatui::backend::TestBackend> {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| config.draw(frame, frame.area()))
            .unwrap();
        terminal
    }
    fn text(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            text.push('\n');
        }
        text
    }
    fn custom() -> Form {
        let mut form = Form::new(&view(), None, ServiceBackend::Custom, None, next_revision());
        form.fields[0] = "My provider".to_owned().into();
        form.fields[1] = "https://example.invalid/v1/".to_owned().into();
        form.fields[3] = "model-a".to_owned().into();
        form
    }
    #[test]
    fn developer_and_openai_share_the_service_only_form() {
        for backend in [ServiceBackend::OpenaiSdk, ServiceBackend::GeminiDeveloper] {
            let mut config = Configuration::new(view());
            config.open_form(None, backend, None);
            let screen = text(&draw(&mut config, 100, 24));
            assert!(screen.contains("API key"));
            assert!(!screen.contains("模型 ID"));
            assert!(matches!(config.key(key(KeyCode::F(5))), Action::Continue));
            let Page::Form(form) = &mut config.page else {
                panic!("form")
            };
            form.fields[0] = "SDK fixture".to_owned().into();
            form.fields[2] = "synthetic-key".to_owned().into();
            let edit = form.edit().unwrap();
            assert_eq!(edit.service.secret.as_deref(), Some("synthetic-key"));
            assert!(edit.model.is_none());
        }
    }
    #[test]
    fn vertex_key_form_is_projectless_masked_and_keeps_saved_auth_mode() {
        let mut config = Configuration::new(view());
        config.open_form(None, ServiceBackend::GoogleVertex, None);
        let Page::Form(form) = &mut config.page else {
            panic!("form")
        };
        assert_eq!(form.focus, 9, "new Vertex starts at authentication choice");
        form.key(key(KeyCode::Right));
        assert_eq!(form.vertex_fields(), &[9, 2, 0]);
        assert!(form.edit().is_err(), "new Key requires a secret");
        form.fields[2] = "synthetic-only-key".to_owned().into();
        let edit = form.edit().unwrap();
        assert!(edit.service.service.vertex.is_none());
        assert!(matches!(
            edit.service.service.auth,
            Authentication::LocalCredential { .. }
        ));
        assert_eq!(edit.service.secret.as_deref(), Some("synthetic-only-key"));
        assert!(edit.model.is_none());
        let screen = text(&draw(&mut config, 120, 28));
        assert!(screen.contains("API Key"));
        assert!(!screen.contains("资源项目 ID"));
        assert!(!screen.contains("synthetic-only-key"));
        assert!(!screen.contains("F5"));
        assert!(matches!(config.key(key(KeyCode::F(5))), Action::Continue));
        let mut saved_view = view();
        saved_view
            .document
            .as_mut()
            .unwrap()
            .models
            .services
            .insert("vertex-key".into(), edit.service.service);
        let mut saved = Form::new(
            &saved_view,
            Some("vertex-key".into()),
            ServiceBackend::GoogleVertex,
            None,
            next_revision(),
        );
        assert!(!saved.vertex_fields().contains(&9));
        assert_eq!(saved.focus, 2);
        assert!(saved.fields[2].text.is_empty());
        let retained = saved.edit().unwrap();
        assert!(retained.service.secret.is_none());
        assert!(retained.service.service.vertex.is_none());
        saved.focus = 9;
        saved.key(key(KeyCode::Left));
        assert!(
            saved.edit().unwrap().service.service.vertex.is_none(),
            "saved auth cannot switch"
        );
        saved.fields[2] = "replacement-fixture".to_owned().into();
        let replaced = saved.edit().unwrap();
        assert_eq!(replaced.service.id.as_deref(), Some("vertex-key"));
        assert_eq!(
            replaced.service.secret.as_deref(),
            Some("replacement-fixture")
        );
    }
    #[test]
    fn google_vertex_form_uses_project_location_and_never_a_key() {
        let mut config = Configuration::new(view());
        config.paste("Vertex");
        assert_eq!(config.providers().len(), 1);
        assert!(config.providers()[0].backend == ServiceBackend::GoogleVertex);
        config.open();
        let screen = text(&draw(&mut config, 120, 24));
        let (title, _, height) = config.presentation();
        assert_eq!(title, ServiceBackend::GoogleVertex.label());
        assert!(height >= 18);
        assert!(screen.contains("标准 Google ADC"));
        assert!(!screen.contains("F5"));
        assert!(matches!(config.key(key(KeyCode::F(5))), Action::Continue));
        let mut form = Form::new(
            &view(),
            None,
            ServiceBackend::GoogleVertex,
            None,
            next_revision(),
        );
        assert_eq!(form.fields[8].text, "global");
        assert!(form.edit().is_err());
        form.fields[7] = "fixture-project".to_owned().into();
        form.fields[2] = "must-not-be-consumed".to_owned().into();
        let edit = form.edit().unwrap();
        assert!(edit.service.secret.is_none());
        assert!(matches!(
            edit.service.service.auth,
            Authentication::GoogleAdc
        ));
        let vertex = edit.service.service.vertex.unwrap();
        assert_eq!(vertex.project, "fixture-project");
        assert_eq!(vertex.location, "global");
        for _ in 0..12 {
            form.change_focus(false);
            assert_ne!(form.focus, 2);
            assert!(form.editable_field() || form.focus == 9);
        }
    }
    #[test]
    fn google_forms_render_distinct_auth_and_narrow_focus() {
        for backend in [
            ServiceBackend::GeminiDeveloper,
            ServiceBackend::GoogleVertex,
        ] {
            let mut config = Configuration::new(view());
            config.open_form(None, backend, None);
            let screen = text(&draw(&mut config, 100, 24));
            if backend == ServiceBackend::GoogleVertex {
                assert!(screen.contains("资源项目 ID"));
                assert!(screen.contains("global"));
                assert!(!screen.contains("API key"));
            } else {
                assert!(screen.contains("API key"));
                assert!(!screen.contains("资源项目 ID"));
            }
            assert!(!screen.contains("模型 ID"));
            let narrow = text(&draw(&mut config, 40, 6));
            assert!(!narrow.contains("模型 ID"));
        }
    }
    #[test]
    fn custom_directory_is_scoped_and_opens_a_draft_only_on_enter() {
        let mut config = Configuration::new(view());
        let (service, saved_model) = {
            let document = config.view.document.as_ref().unwrap();
            let (_, profile) = document.models.profiles.iter().next().unwrap();
            assert!(
                document.models.services[&profile.service]
                    .backend
                    .is_custom()
            );
            (profile.service.clone(), profile.model.clone())
        };
        let version = config.view.version.clone();
        config.open_form(Some(service.clone()), ServiceBackend::Custom, None);
        assert!(
            matches!(config.key(key(KeyCode::F(5))), Action::Command(Command::DiscoverService(id)) if id == service)
        );
        assert!(
            matches!(config.key(key(KeyCode::Esc)), Action::Command(Command::CancelDiscovery(id)) if id == service)
        );
        assert!(matches!(&config.page, Page::Form(form) if !form.dirty()));
        assert!(
            matches!(config.key(key(KeyCode::F(5))), Action::Command(Command::DiscoverService(id)) if id == service)
        );
        config.view.catalogs.insert(
            service.clone(),
            crate::model_catalog::CatalogView {
                loading: false,
                error: None,
                updated_at_unix_seconds: None,
                insufficient_models: 0,
                candidates: Some(vec![
                    (saved_model, "Already configured".into()),
                    ("qa-test-candidate".into(), "Fresh candidate".into()),
                ]),
            },
        );
        let rendered = text(&draw(&mut config, 100, 32));
        assert!(rendered.contains("Fresh candidate"), "{rendered}");
        assert!(!rendered.contains("Already configured"), "{rendered}");
        assert!(matches!(config.key(key(KeyCode::Enter)), Action::Continue));
        assert!(matches!(&config.page, Page::Form(form)
            if form.service_id.as_deref() == Some(service.as_str())
                && form.profile_id.is_none()
                && form.fields[3].text == "qa-test-candidate"
                && form.dirty()));
        assert_eq!(config.view.version, version);
        assert!(
            !config
                .view
                .document
                .as_ref()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "qa-test-candidate")
        );
    }

    #[test]
    fn sdk_disconnect_and_visibility_have_provider_list_actions() {
        let mut config = Configuration::new(view());
        let document = config.view.document.as_mut().unwrap();
        let service = document.models.services.values_mut().next().unwrap();
        service.backend = ServiceBackend::OpenaiSdk;
        service.auth = Authentication::BearerEnv {
            variable: "TEST_KEY".into(),
        };
        config.selected = config
            .providers()
            .iter()
            .position(|row| row.id.is_some() && row.backend == ServiceBackend::OpenaiSdk)
            .unwrap();
        let id = config.providers()[config.selected].id.clone().unwrap();
        assert!(matches!(config.key(key(KeyCode::F(4))), Action::Continue));
        assert!(
            matches!(config.key(key(KeyCode::Enter)), Action::Command(Command::DisconnectService { service }) if service == id)
        );
        config.key(key(KeyCode::Esc));
        config.selected = config
            .providers()
            .iter()
            .position(|row| row.id.as_ref() == Some(&id))
            .unwrap();
        assert!(
            matches!(config.key(key(KeyCode::F(8))), Action::Command(Command::SetServiceVisibility { service, visible: false }) if service == id)
        );
    }

    #[test]
    fn custom_delete_previews_affected_models_before_dispatch() {
        let mut config = Configuration::new(view());
        config.selected = config
            .providers()
            .iter()
            .position(|row| row.id.is_some() && row.backend == ServiceBackend::Custom)
            .unwrap();
        assert!(matches!(config.key(key(KeyCode::F(4))), Action::Continue));
        assert!(config.feedback().contains("断开"));
        assert!(matches!(
            config.key(key(KeyCode::Enter)),
            Action::Command(Command::DisconnectService { .. })
        ));
    }

    #[test]
    fn deletion_confirmation_cannot_follow_a_changed_configuration_version() {
        let mut config = Configuration::new(view());
        config.selected = config
            .providers()
            .iter()
            .position(|row| row.id.is_some() && row.backend == ServiceBackend::Custom)
            .unwrap();
        config.key(key(KeyCode::F(4)));
        let mut latest = config.view.clone();
        latest.version =
            crate::config_store::ConfigSnapshot::unreadable("fixture reload").version();
        config.refresh(latest);
        assert!(matches!(config.key(key(KeyCode::Enter)), Action::Continue));
        assert!(matches!(config.page, Page::Providers));
        assert!(config.feedback().contains("配置已变化"));
    }

    #[test]
    fn hidden_services_stay_in_configuration_and_offer_show_action() {
        let mut config = Configuration::new(view());
        let document = config.view.document.as_mut().unwrap();
        let (id, service) = document.models.services.iter_mut().next().unwrap();
        let id = id.clone();
        service.visible = false;
        config.selected = config
            .providers()
            .iter()
            .position(|row| row.id.as_deref() == Some(&id))
            .unwrap();
        assert!(text(&draw(&mut config, 100, 28)).contains("已隐藏"));
        assert!(
            matches!(config.key(key(KeyCode::F(8))), Action::Command(Command::SetServiceVisibility { service, visible: true }) if service == id)
        );
    }

    #[test]
    fn lifecycle_prompts_are_localized_and_delete_cancel_keeps_the_service() {
        let mut config = Configuration::new(view());
        config.selected = config
            .providers()
            .iter()
            .position(|row| row.id.is_some() && row.backend == ServiceBackend::Custom)
            .unwrap();
        config.key(key(KeyCode::F(4)));
        for (locale_id, expected) in [
            ("en", "Conversation history is kept"),
            ("zh-Hans", "对话历史保留"),
            ("zh-Hant", "對話歷史保留"),
        ] {
            let locale = LocaleSnapshot::new(locale_id).unwrap();
            assert!(config.feedback_localized(&locale).contains(expected));
        }
        assert!(matches!(config.key(key(KeyCode::Esc)), Action::Continue));
        assert!(matches!(config.page, Page::Providers));
        assert!(
            config
                .providers()
                .iter()
                .any(|row| row.id.is_some() && row.backend == ServiceBackend::Custom)
        );
    }

    #[test]
    fn custom_can_explicitly_clear_an_existing_authentication_binding() {
        let mut config = Configuration::new(view());
        let mut form = custom();
        form.service_id = Some("custom-existing".into());
        form.service.auth = Authentication::BearerEnv {
            variable: "TEST_KEY".into(),
        };
        config.page = Page::Form(Box::new(form));
        config.key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        let Page::Form(form) = &config.page else {
            panic!("draft retained")
        };
        assert!(matches!(
            form.edit().unwrap().service.service.auth,
            Authentication::None
        ));
        assert!(form.dirty());
    }
    #[test]
    fn custom_messages_is_a_keyboard_protocol_and_has_distinct_image_opt_in() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        let Page::Form(form) = &mut config.page else {
            unreachable!();
        };
        form.focus = 4;
        form.key(key(KeyCode::Right));
        assert_eq!(form.edit().unwrap().model.unwrap().1.protocol, "responses");
        form.key(key(KeyCode::Right));
        let actual = form.edit().unwrap().model.unwrap().1;
        assert_eq!(actual.protocol, "anthropic_messages");
        assert_eq!(actual.reasoning, clew::ReasoningPolicy::ServiceDefault);
        assert!(!actual.tool_image_input);
        assert!(!form.shows_additional_tools());
        form.focus = 6;
        form.key(key(KeyCode::Tab));
        assert_eq!(form.focus, CUSTOM_TOOL_IMAGES);
        let compact = text(&draw(&mut config, 52, 13));
        assert!(compact.contains("[ ] 工具回图"));
        assert!(!compact.contains("增量工具声明"));
        let Page::Form(form) = &mut config.page else {
            unreachable!();
        };
        let field = form
            .regions
            .iter()
            .find(|(index, _)| *index == CUSTOM_TOOL_IMAGES)
            .unwrap()
            .1;
        assert!(matches!(
            config.mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: field.x,
                row: field.y,
                modifiers: KeyModifiers::NONE,
            }),
            Action::Continue
        ));
        assert!(text(&draw(&mut config, 52, 13)).contains("[x] 工具回图"));
        let Action::Command(Command::SaveProvider(edit)) =
            config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        else {
            panic!("save Anthropic Custom");
        };
        let profile = edit.model.unwrap().1;
        assert_eq!(profile.protocol, "anthropic_messages");
        assert!(profile.tool_image_input);
        assert_eq!(profile.image_input, Default::default());

        let Page::Form(form) = &mut config.page else {
            unreachable!();
        };
        form.focus = 3;
        form.paste("-different-model");
        assert!(!form.edit().unwrap().model.unwrap().1.tool_image_input);
        form.focus = 4;
        form.key(key(KeyCode::Left));
        assert_eq!(form.protocol, RESPONSES_PROTOCOL);
        assert!(form.shows_additional_tools() && form.shows_tool_images());
        form.key(key(KeyCode::Left));
        assert_eq!(form.protocol, CHAT_PROTOCOL);
        assert!(!form.shows_tool_images());
    }

    #[test]
    fn anthropic_sdk_is_reachable_and_dispatches_only_the_shared_fixed_service_form() {
        let mut config = Configuration::new(view());
        config.paste("Anthropic");
        let providers = config.providers();
        assert_eq!(providers.len(), 1);
        assert!(providers[0].backend == ServiceBackend::AnthropicSdk);
        assert!(matches!(config.key(key(KeyCode::Enter)), Action::Continue));
        assert!(matches!(config.key(key(KeyCode::Enter)), Action::Continue));
        assert!(config.feedback().contains("API"));
        config.paste("fixture-key-not-for-network");
        let screen = text(&draw(&mut config, 100, 24));
        assert!(screen.contains("API key"));
        assert!(!screen.contains("fixture-key-not-for-network"));
        assert!(!screen.contains("模型 ID"));
        let Action::Command(Command::SaveProvider(edit)) = config.key(key(KeyCode::Enter)) else {
            panic!("official service save must use the ordinary manager command");
        };
        assert!(edit.service.service.backend == ServiceBackend::AnthropicSdk);
        assert!(edit.service.service.base_url.is_empty());
        assert_eq!(
            edit.service.service.effective_url(),
            "https://api.anthropic.com/v1/"
        );
        assert_eq!(
            edit.service.secret.as_deref(),
            Some("fixture-key-not-for-network")
        );
        assert!(
            edit.model.is_none(),
            "service form must not invent a selection"
        );
    }

    #[test]
    fn custom_tool_images_cannot_follow_a_reloaded_endpoint_model_or_protocol() {
        for changed in ["endpoint", "model", "protocol"] {
            let mut initial = view();
            let doc = initial.document.as_mut().unwrap();
            let id = "strata";
            let profile = doc.models.profiles.get_mut(id).unwrap();
            profile.protocol = "anthropic_messages".into();
            profile.tool_image_input = false;
            let service_id = profile.service.clone();
            let mut form = Form::new(
                &initial,
                Some(service_id.clone()),
                ServiceBackend::Custom,
                Some(id.into()),
                next_revision(),
            );
            form.focus = CUSTOM_TOOL_IMAGES;
            form.key(key(KeyCode::Char(' ')));
            assert!(form.tool_images);

            let mut latest = initial.clone();
            let doc = latest.document.as_mut().unwrap();
            match changed {
                "endpoint" => {
                    doc.models.services.get_mut(&service_id).unwrap().base_url =
                        "https://different.example.test/v1/".into()
                }
                "model" => {
                    doc.models.profiles.get_mut(id).unwrap().model = "different-model".into()
                }
                "protocol" => {
                    doc.models.profiles.get_mut(id).unwrap().protocol = "responses".into()
                }
                _ => unreachable!(),
            };
            form.rebase(&latest).unwrap();
            assert!(
                !form.edit().unwrap().model.unwrap().1.tool_image_input,
                "{changed}"
            );
        }
    }

    #[test]
    fn custom_additional_tools_keyboard_roundtrip_and_hint() {
        let mut config = Configuration::new(view());
        let mut form = custom();
        assert!(!form.edit().unwrap().service.service.additional_tools);
        form.focus = 6;
        form.key(key(KeyCode::Tab));
        assert_eq!(form.focus, CUSTOM_ADDITIONAL_TOOLS);
        form.confirm_shared = true;
        form.key(key(KeyCode::Char(' ')));
        assert!(form.dirty());
        assert!(!form.confirm_shared);
        assert!(form.edit().unwrap().service.service.additional_tools);
        form.protocol = 0;
        assert!(form.edit().unwrap().service.service.additional_tools);
        config.page = Page::Form(Box::new(form));
        let body = text(&draw(&mut config, 100, 28));
        assert!(body.contains("[x] 增量工具声明"));
        assert!(body.contains("仅在确认端点支持"));
        let Page::Form(form) = &mut config.page else {
            unreachable!()
        };
        form.focus = 1;
        form.paste("changed");
        assert!(!form.additional_tools);
    }

    #[test]
    fn custom_additional_tools_rebase_does_not_transfer_to_concurrently_changed_endpoint() {
        let old = view();
        let (id, _) = old
            .document
            .as_ref()
            .unwrap()
            .models
            .services
            .iter()
            .find(|(_, service)| service.backend.is_custom())
            .unwrap();
        let mut form = Form::new(
            &old,
            Some(id.clone()),
            ServiceBackend::Custom,
            None,
            next_revision(),
        );
        form.focus = CUSTOM_ADDITIONAL_TOOLS;
        form.key(key(KeyCode::Char(' ')));
        assert!(form.additional_tools);
        let mut latest = old.clone();
        let service = latest
            .document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut(id)
            .unwrap();
        let endpoint = "https://different.example.test/v1/";
        service.base_url = endpoint.into();
        service.additional_tools = false;
        form.rebase(&latest).unwrap();
        assert_eq!(form.fields[1].text, endpoint);
        assert!(!form.edit().unwrap().service.service.additional_tools);
    }

    #[test]
    fn new_custom_responses_defaults_to_service_default() {
        let mut form = custom();
        form.protocol = 1;
        let edit = form.edit().unwrap();
        let (_, profile) = edit.model.unwrap();
        assert_eq!(profile.reasoning, clew::ReasoningPolicy::ServiceDefault);
        assert!(profile.responses_reasoning_levels.is_empty());
        let mut saved = profile;
        saved.responses_reasoning_levels = vec!["medium".into()];
        form.profile = Some(saved);
        form.protocol = 0;
        assert_eq!(
            form.edit().unwrap().model.unwrap().1.reasoning,
            clew::ReasoningPolicy::Off
        );
        assert!(
            form.edit()
                .unwrap()
                .model
                .unwrap()
                .1
                .responses_reasoning_levels
                .is_empty()
        );
    }

    #[test]
    fn protocol_labels_use_official_names_in_every_locale() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        for id in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(id).unwrap();
            for (protocol, expected) in [
                (CHAT_PROTOCOL, "OpenAI Chat Completions"),
                (RESPONSES_PROTOCOL, "OpenAI Responses"),
                (ANTHROPIC_PROTOCOL, "Anthropic Messages"),
            ] {
                let Page::Form(form) = &mut config.page else {
                    unreachable!()
                };
                form.protocol = protocol;
                let mut terminal =
                    ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 32)).unwrap();
                terminal
                    .draw(|frame| config.draw_localized(frame, frame.area(), &locale))
                    .unwrap();
                assert!(
                    text(&terminal).contains(expected),
                    "{id} protocol {protocol} must render {expected}"
                );
            }
        }
    }

    #[test]
    fn language_changes_relabel_the_same_draft_without_changing_inputs() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        config.status = messages::provider_reloaded().into();
        let original = match &config.page {
            Page::Form(form) => form.values(),
            _ => unreachable!(),
        };
        for (id, expected) in [
            ("en", "Service name"),
            ("zh-Hans", "接入名称"),
            ("zh-Hant", "服務名稱"),
        ] {
            let locale = LocaleSnapshot::new(id).unwrap();
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 32)).unwrap();
            terminal
                .draw(|frame| config.draw_localized(frame, frame.area(), &locale))
                .unwrap();
            assert!(text(&terminal).contains(expected));
            let Page::Form(form) = &config.page else {
                unreachable!()
            };
            assert_eq!(form.values(), original);
        }
    }
    #[test]
    fn ordinary_shared_word_error_never_grants_shared_confirmation() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        config.receive(
            view(),
            &Err(ManagementError::Failure {
                kind: ManagementErrorKind::InvalidConfiguration,
                message: "共享目录写入失败".into(),
            }),
        );
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert!(!form.confirm_shared);
        assert!(!form.edit().unwrap().service.confirm_shared);
        assert!(
            LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&config.status)
                .contains("共享目录写入失败")
        );
    }
    #[test]
    fn typed_shared_confirmation_lists_affected_models_without_closing() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        config.receive(
            view(),
            &Err(
                crate::model_management::ManagementError::SharedConfirmation {
                    affected: vec!["model-a".to_owned(), "model-b".to_owned()],
                },
            ),
        );
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert!(form.edit().unwrap().service.confirm_shared);
        assert!(!config.finished);
        let rendered = text(&draw(&mut config, 88, 26));
        assert!(rendered.contains("model-a") && rendered.contains("model-b"));
    }
    #[test]
    fn shared_confirmation_is_invalidated_by_keyboard_paste_and_protocol_edits() {
        for field in [0, 1, 2, 3, 5, 6] {
            for paste in [false, true] {
                let mut config = Configuration::new(view());
                let mut form = custom();
                form.fields[5] = "262144".to_owned().into();
                form.fields[6] = "4096".to_owned().into();
                form.focus = field;
                config.page = Page::Form(Box::new(form));
                config.receive(
                    view(),
                    &Err(ManagementError::SharedConfirmation {
                        affected: vec!["model-b".to_owned()],
                    }),
                );
                if paste {
                    config.paste("1");
                } else {
                    config.key(key(KeyCode::Char('1')));
                }
                let Action::Command(Command::SaveProvider(edit)) =
                    config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
                else {
                    panic!("valid edited draft must dispatch save");
                };
                assert!(!edit.service.confirm_shared, "field {field}, paste {paste}");
                assert!(config.status.is_empty());
            }
        }
        for backend in [ServiceBackend::Custom, ServiceBackend::DeepseekSdk] {
            let mut config = Configuration::new(view());
            let mut form = if backend == ServiceBackend::Custom {
                custom()
            } else {
                let mut form = Form::new(&view(), None, backend, None, next_revision());
                form.paste("fake-key");
                form
            };
            form.focus = if backend == ServiceBackend::Custom {
                4
            } else {
                2
            };
            config.page = Page::Form(Box::new(form));
            config.receive(
                view(),
                &Err(ManagementError::SharedConfirmation {
                    affected: vec!["model-b".to_owned()],
                }),
            );
            config.key(key(if backend == ServiceBackend::Custom {
                KeyCode::Right
            } else {
                KeyCode::Backspace
            }));
            let Action::Command(Command::SaveProvider(edit)) =
                config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
            else {
                panic!("valid edited draft must dispatch save");
            };
            assert!(!edit.service.confirm_shared);
        }
    }
    #[test]
    fn shared_confirmation_survives_navigation_and_unchanged_input() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        config.receive(
            view(),
            &Err(ManagementError::SharedConfirmation {
                affected: vec!["model-b".to_owned()],
            }),
        );
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        let revision = form.revision;
        config.paste("\r\n");
        for code in [
            KeyCode::Left,
            KeyCode::Home,
            KeyCode::Backspace,
            KeyCode::Tab,
        ] {
            config.key(key(code));
        }
        if let Page::Form(form) = &mut config.page {
            form.focus = 5;
        }
        config.key(key(KeyCode::Char('x')));
        config.paste("-1k");
        config.paste("");
        let Action::Command(Command::SaveProvider(edit)) =
            config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        else {
            panic!("unchanged valid draft must dispatch save");
        };
        assert!(edit.service.confirm_shared);
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert_eq!(form.revision, revision);
        assert!(config.feedback().contains("model-b"));
        config.receive(
            view(),
            &Err(ManagementError::Failure {
                kind: ManagementErrorKind::ConfigurationWrite,
                message: "文件写入失败".into(),
            }),
        );
        let Action::Command(Command::SaveProvider(edit)) =
            config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        else {
            panic!("unchanged retry must dispatch save");
        };
        assert!(edit.service.confirm_shared);
    }
    #[test]
    fn shared_confirmation_after_edit_requires_prompt_before_persisting() {
        let path = std::env::temp_dir().join(crate::new_runtime_id("shared-draft"));
        let original = include_str!("../../config.example.json");
        std::fs::write(&path, original).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load().unwrap();
        let mut manager = crate::model_management::ModelManagement::new(store, snapshot);
        let mut config = Configuration::new(manager.view());
        config.open_form(
            Some("strata".to_owned()),
            ServiceBackend::Custom,
            Some("strata".to_owned()),
        );
        if let Page::Form(form) = &mut config.page {
            form.focus = 1;
        }
        config.paste("/first");
        for suffix in [Some("/second"), None] {
            let Action::Command(command) =
                config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
            else {
                panic!("save must dispatch");
            };
            let result = manager.execute_at(command, &config.view.version);
            assert!(matches!(
                &result,
                Err(ManagementError::SharedConfirmation { affected })
                    if affected == &["qwen3.8-flash-next-iq2_xs".to_owned()]
            ));
            config.receive(manager.view(), &result);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
            if let Some(suffix) = suffix {
                config.paste(suffix);
            }
        }
        let mut external = manager.view().document.unwrap();
        external.models.profiles.insert(
            "extra".to_owned(),
            external.models.profiles["strata"].clone(),
        );
        let external_bytes = serde_json::to_vec_pretty(&external).unwrap();
        std::fs::write(&path, &external_bytes).unwrap();
        manager.execute(Command::Reload).unwrap();
        config.refresh(manager.view());
        let Action::Command(command) =
            config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        else {
            panic!("stale form must dispatch save for version rejection");
        };
        let result = manager.execute_at(command, &config.view.version);
        assert_eq!(
            result.as_ref().err().unwrap().kind(),
            ManagementErrorKind::VersionConflict
        );
        config.receive(manager.view(), &result);
        assert_eq!(std::fs::read(&path).unwrap(), external_bytes);
        let Action::Command(command) =
            config.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL))
        else {
            panic!("explicit reload must dispatch");
        };
        let result = manager.execute_at(command, &config.view.version);
        assert!(matches!(result, Ok(Effect::Reloaded)));
        config.receive(manager.view(), &result);
        let Action::Command(command) =
            config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        else {
            panic!("rebased draft must request confirmation for new impact");
        };
        let result = manager.execute_at(command, &config.view.version);
        assert!(matches!(
            &result,
            Err(ManagementError::SharedConfirmation { affected }) if affected.len() == 2
        ));
        config.receive(manager.view(), &result);
        assert_eq!(std::fs::read(&path).unwrap(), external_bytes);
        let Action::Command(command) =
            config.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        else {
            panic!("unchanged second save must dispatch");
        };
        let result = manager.execute_at(command, &config.view.version);
        assert!(matches!(result, Ok(Effect::ProviderSaved)));
        config.receive(manager.view(), &result);
        assert!(config.finished);
        let document = manager.view().document.unwrap();
        assert!(
            document.models.services["strata"]
                .base_url
                .ends_with("/first/second")
        );
        assert_eq!(document.models.profiles.len(), 4);
        assert_eq!(document.models.default_profile.as_deref(), Some("deepseek"));
        for suffix in ["", ".bak", ".lock"] {
            let file = std::path::PathBuf::from(format!("{}{suffix}", path.display()));
            if file.exists() {
                std::fs::remove_file(file).unwrap();
            }
        }
    }
    #[test]
    fn configuration_failures_keep_draft_and_give_operation_specific_guidance() {
        use crate::model_management::{ManagementError, ManagementErrorKind};
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        config.receive(
            view(),
            &Err(ManagementError::Failure {
                kind: ManagementErrorKind::VersionConflict,
                message: "配置版本变化".into(),
            }),
        );
        assert!(
            LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&config.status)
                .contains("Ctrl+R")
        );
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert_eq!(form.fields[0].text, "My provider");
        assert!(!config.finished);
        for kind in [
            ManagementErrorKind::InvalidConfiguration,
            ManagementErrorKind::CredentialStorage,
            ManagementErrorKind::ConfigurationWrite,
        ] {
            config.receive(
                view(),
                &Err(ManagementError::Failure {
                    kind,
                    message: "失败".into(),
                }),
            );
            assert!(
                !LocaleSnapshot::new("zh-Hans")
                    .unwrap()
                    .text(&config.status)
                    .contains("Ctrl+R")
            );
            assert!(!config.finished);
        }
    }
    #[test]
    fn shared_feedback_scrolls_all_affected_items_without_moving_form_focus() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        let affected = (0..24).map(|i| format!("affected-model-{i:02}")).collect();
        config.receive(
            view(),
            &Err(ManagementError::SharedConfirmation { affected }),
        );
        draw(&mut config, 44, 18);
        assert!(config.feedback_max_scroll > 0);
        for _ in 0..100 {
            config.key(key(KeyCode::PageDown));
        }
        assert!(text(&draw(&mut config, 44, 18)).contains("affected-model-23"));
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert_eq!(form.focus, 0);
        assert!(form.edit().unwrap().service.confirm_shared);
        let region = config.feedback_area;
        config.mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: region.x,
            row: region.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(config.feedback_scroll, config.feedback_max_scroll - 1);
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert_eq!(form.focus, 0);
        for (width, height) in [(22, 5), (44, 18), (88, 26)] {
            let mut terminal = draw(&mut config, width, height);
            use ratatui::backend::Backend;
            let cursor = terminal.backend_mut().get_cursor_position().unwrap();
            assert!(cursor.x < width && cursor.y < height);
        }
        config.page = Page::Form(Box::new(Form::new(
            &view(),
            None,
            ServiceBackend::DeepseekSdk,
            None,
            next_revision(),
        )));
        config.receive(
            view(),
            &Err(ManagementError::SharedConfirmation {
                affected: (0..8).map(|i| format!("sdk-affected-{i}")).collect(),
            }),
        );
        draw(&mut config, 64, 8);
        for _ in 0..100 {
            config.key(key(KeyCode::PageDown));
        }
        assert!(text(&draw(&mut config, 64, 8)).contains("sdk-affected-7"));
    }
    #[test]
    fn save_failure_overrides_probe_only_until_actual_draft_change() {
        let mut config = Configuration::new(view());
        let form = custom();
        let revision = form.revision;
        config.page = Page::Form(Box::new(form));
        let mut latest = view();
        latest.draft_probe = Some(crate::model_management::DraftProbeView {
            revision,
            running: false,
            result: Some("测试成功".into()),
        });
        config.receive(
            latest,
            &Err(ManagementError::Failure {
                kind: ManagementErrorKind::ConfigurationWrite,
                message: "文件写入失败".into(),
            }),
        );
        assert!(config.feedback().contains("文件写入失败"));
        config.key(key(KeyCode::Tab));
        assert!(config.feedback().contains("文件写入失败"));
        config.paste("edited");
        assert!(config.status.is_empty());
        assert!(!config.feedback().contains("测试成功"));
    }
    #[test]
    fn custom_capacity_defaults_are_empty_placeholders_and_numbers_override() {
        let mut form = custom();
        assert!(form.fields[5].text.is_empty() && form.fields[6].text.is_empty());
        let edit = form.edit().unwrap();
        let profile = edit.model.unwrap().1;
        assert_eq!(
            (profile.context_window_tokens, profile.max_output_tokens),
            (262144, 4096)
        );
        form.focus = 5;
        form.paste("65536");
        assert_eq!(
            form.edit().unwrap().model.unwrap().1.context_window_tokens,
            65536
        );
        for invalid in ["256k", "-100", "+100", "1.2", " 100", "１００", "10\n"] {
            let before = form.fields[5].text.clone();
            form.paste(invalid);
            assert_eq!(form.fields[5].text, before);
            assert!(
                LocaleSnapshot::new("zh-Hans")
                    .unwrap()
                    .text(&form.input_notice)
                    .contains("纯数字")
            );
        }
        let before = form.fields[5].text.clone();
        form.key(key(KeyCode::Char('k')));
        assert_eq!(form.fields[5].text, before);
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        let rendered = text(&draw(&mut config, 88, 26));
        assert!(rendered.contains("默认256k") && rendered.contains("默认4k"));
    }
    #[test]
    fn editing_preserves_existing_capacity_authentication_and_hidden_settings() {
        let view = view();
        let (id, profile) = view
            .document
            .as_ref()
            .unwrap()
            .models
            .profiles
            .iter()
            .next()
            .unwrap();
        let form = Form::new(
            &view,
            Some(profile.service.clone()),
            ServiceBackend::Custom,
            Some(id.clone()),
            next_revision(),
        );
        let edit = form.edit().unwrap();
        assert_eq!(edit.model.as_ref().unwrap().0.as_ref(), Some(id));
        assert!(&edit.model.unwrap().1 == profile);
        assert!(
            edit.service.service
                == view.document.as_ref().unwrap().models.services[&profile.service]
        );
        assert!(edit.service.secret.is_none());
    }
    #[test]
    fn glm_minimax_sdk_entries_use_separate_key_forms() {
        for label in ["GLM SDK", "MiniMax SDK"] {
            let mut config = Configuration::new(view());
            config.paste(label);
            assert_eq!(config.providers().len(), 1);
            config.key(key(KeyCode::Enter));
            let Page::Form(form) = &mut config.page else {
                panic!("SDK key form")
            };
            assert!(!form.custom());
            assert_eq!(form.focus, 2);
            assert!(form.edit().is_err());
            form.paste("fake-sdk-key");
            let edit = form.edit().unwrap();
            assert_eq!(edit.service.service.backend.label(), label);
            assert!(edit.model.is_none());
        }
    }

    #[test]
    fn kimi_sdk_entry_uses_key_form_without_protocol_choice() {
        let mut config = Configuration::new(view());
        config.paste("Kimi SDK");
        assert_eq!(config.providers().len(), 1);
        config.key(key(KeyCode::Enter));
        let Page::Form(form) = &mut config.page else {
            panic!("Kimi key form")
        };
        assert!(!form.custom());
        assert_eq!(form.focus, 2);
        assert!(form.edit().is_err());
        form.paste("fake-kimi-key");
        let edit = form.edit().unwrap();
        assert_eq!(edit.service.service.backend.label(), "Kimi SDK");
        assert!(edit.model.is_none());
    }

    #[test]
    fn opencode_go_entry_uses_explicit_key_form_without_protocol_choice() {
        let mut config = Configuration::new(view());
        config.paste("OpenCode Go");
        assert_eq!(config.providers().len(), 1);
        assert_eq!(config.providers()[0].label, "OpenCode Go");
        config.key(key(KeyCode::Enter));
        let Page::Form(form) = &mut config.page else {
            panic!("Go key form");
        };
        assert!(!form.custom());
        assert_eq!(form.focus, 2);
        assert!(form.edit().is_err());
        form.paste("fake-opencode-go-key");
        let edit = form.edit().unwrap();
        assert_eq!(edit.service.service.backend.label(), "OpenCode Go");
        assert_eq!(edit.service.secret.as_deref(), Some("fake-opencode-go-key"));
        assert!(edit.model.is_none());
    }

    #[test]
    fn openai_sdk_entry_uses_existing_key_form_without_custom_fields() {
        let mut config = Configuration::new(view());
        config.paste("OpenAI");
        assert_eq!(config.providers().len(), 1);
        assert!(config.providers()[0].backend == ServiceBackend::OpenaiSdk);
        config.key(key(KeyCode::Enter));
        let Page::Form(form) = &mut config.page else {
            panic!("SDK key form")
        };
        assert!(!form.custom());
        assert_eq!(form.focus, 2);
        form.paste("fake-openai-key");
        let edit = form.edit().unwrap();
        assert!(edit.service.service.backend == ServiceBackend::OpenaiSdk);
        assert_eq!(edit.service.secret.as_deref(), Some("fake-openai-key"));
        assert!(edit.model.is_none());
    }

    #[test]
    fn provider_search_mouse_and_keyboard_select_exact_entries() {
        let mut config = Configuration::new(view());
        let mut terminal = draw(&mut config, 76, 20);
        assert!(text(&terminal).contains("SDK") && text(&terminal).contains("Custom"));
        config.paste("MiMo");
        assert_eq!(config.providers().len(), 2);
        terminal = draw(&mut config, 76, 20);
        use ratatui::backend::Backend;
        assert!(terminal.backend_mut().get_cursor_position().unwrap().x < 76);
        let point = (config.list_area.x, config.list_area.y + 1);
        let mouse = |kind| MouseEvent {
            kind,
            column: point.0,
            row: point.1,
            modifiers: KeyModifiers::NONE,
        };
        config.mouse(mouse(MouseEventKind::Moved));
        assert_eq!(config.hover, Some(0));
        assert!(matches!(config.page, Page::Providers));
        config.mouse(mouse(MouseEventKind::ScrollDown));
        assert_eq!(config.selected, 0); // All filtered rows fit; scrolling has no effect.
        draw(&mut config, 76, 20);
        config.mouse(mouse(MouseEventKind::Down(MouseButton::Left)));
        let Page::Form(form) = &config.page else {
            panic!("click opens key form")
        };
        assert!(form.service.backend == ServiceBackend::MimoApiSdk);
        assert_eq!(form.focus, 2);
        assert!(text(&draw(&mut config, 68, 6)).contains("API key"));
    }
    #[test]
    fn custom_buttons_dispatch_draft_probe_and_save_with_unique_revisions() {
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        draw(&mut config, 88, 26);
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        let revision = form.revision;
        let test = form.regions.iter().find(|(id, _)| *id == 7).unwrap().1;
        let save = form.regions.iter().find(|(id, _)| *id == 8).unwrap().1;
        let click = |a: Rect| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: a.x,
            row: a.y,
            modifiers: KeyModifiers::NONE,
        };
        assert!(
            matches!(config.mouse(click(test)),Action::Command(Command::ProbeProvider{revision:r,..}) if r==revision)
        );
        assert!(matches!(
            config.mouse(click(save)),
            Action::Command(Command::SaveProvider(_))
        ));
        let Page::Form(form) = &mut config.page else {
            unreachable!()
        };
        form.focus = 0;
        form.key(key(KeyCode::Char('x')));
        assert_ne!(form.revision, revision);
        assert_ne!(custom().revision, revision);
        config.receive(view(), &Ok(Effect::ProviderSaved));
        assert!(config.finished(&Ok(Effect::ProviderSaved)));
    }
    #[test]
    fn sdk_form_has_only_masked_key_and_retains_legacy_service_fields() {
        let mut view = view();
        let service = view
            .document
            .as_mut()
            .unwrap()
            .models
            .services
            .values_mut()
            .next()
            .unwrap();
        service.backend = ServiceBackend::DeepseekSdk;
        let id = view
            .document
            .as_ref()
            .unwrap()
            .models
            .services
            .keys()
            .next()
            .unwrap()
            .clone();
        let original = view.document.as_ref().unwrap().models.services[&id].clone();
        let mut form = Form::new(
            &view,
            Some(id),
            ServiceBackend::DeepseekSdk,
            None,
            next_revision(),
        );
        form.paste("masked-test-key");
        let edit = form.edit().unwrap();
        assert_eq!(edit.service.service.base_url, original.base_url);
        assert_eq!(edit.service.service.extra_body, original.extra_body);
        assert!(edit.model.is_none());
        let mut config = Configuration::new(view);
        config.page = Page::Form(Box::new(form));
        let rendered = text(&draw(&mut config, 68, 6));
        assert!(!rendered.contains("masked-test-key") && !rendered.contains("接口协议"));
    }
    #[test]
    fn multiprofile_custom_requires_explicit_target_and_keeps_all_choices() {
        let mut view = view();
        let d = view.document.as_mut().unwrap();
        let template = d.models.profiles.values().next().unwrap().clone();
        d.models
            .profiles
            .insert("other-profile".to_owned(), template.clone());
        let mut config = Configuration::new(view);
        let id = template.service;
        config.selected = config
            .providers()
            .iter()
            .position(|r| r.id.as_ref() == Some(&id))
            .unwrap();
        config.open();
        assert!(matches!(config.page, Page::Profiles(_)));
        let choices = config.profiles(&id);
        assert!(choices.len() > 1);
        config.selected = choices.len();
        config.key(key(KeyCode::Enter));
        let Page::Form(form) = config.page else {
            unreachable!()
        };
        assert!(form.profile_id.is_none() && form.fields[3].text.is_empty());
    }
    #[test]
    fn huge_numeric_capacity_never_panics_and_short_forms_keep_cursor_visible() {
        let mut form = custom();
        form.focus = 5;
        form.paste(&u64::MAX.to_string());
        assert!(form.edit().is_ok());
        form.fields[5].clear();
        form.paste("18446744073709551616");
        assert!(form.edit().is_err());
        let mut config = Configuration::new(view());
        config.page = Page::Form(Box::new(custom()));
        for focus in 0..7 {
            if focus == 4 {
                continue;
            }
            if let Page::Form(form) = &mut config.page {
                form.focus = focus;
            }
            let mut terminal = draw(&mut config, 22, 3);
            use ratatui::backend::Backend;
            let cursor = terminal.backend_mut().get_cursor_position().unwrap();
            assert!(cursor.x < 22 && cursor.y < 3);
        }
    }
    #[test]
    fn provider_list_ignores_removed_advanced_shortcut() {
        let mut config = Configuration::new(view());
        assert!(matches!(config.key(key(KeyCode::F(3))), Action::Continue));
        assert!(matches!(config.page, Page::Providers));
        assert!(!text(&draw(&mut config, 76, 20)).contains("F3"));
        assert!(matches!(config.key(key(KeyCode::Esc)), Action::Done));
    }
    #[test]
    fn provider_wheel_moves_viewport_immediately_and_form_background_is_inert() {
        let mut view = view();
        let document = view.document.as_mut().unwrap();
        let template = document.models.services.values().next().unwrap().clone();
        for i in 0..30 {
            let mut service = template.clone();
            service.display_name = Some(format!("Custom {i:02}"));
            document
                .models
                .services
                .insert(format!("custom-{i}"), service);
        }
        let mut config = Configuration::new(view);
        draw(&mut config, 76, 10);
        let area = config.list_area;
        config.mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: area.x,
            row: area.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(config.list.offset(), 1);
        draw(&mut config, 76, 10);
        assert_eq!(config.list.offset(), 1);
        config.page = Page::Form(Box::new(custom()));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal
            .draw(|frame| config.draw(frame, Rect::new(10, 5, 80, 20)))
            .unwrap();
        let wheel = |column, row| MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        config.mouse(wheel(0, 0));
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert_eq!(form.focus, 0);
        config.mouse(wheel(10, 5));
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert_eq!(form.focus, 1);
    }
    #[test]
    fn explicit_reload_rebases_modified_fields_and_retains_latest_hidden_settings() {
        let old = view();
        let (profile_id, profile) = old
            .document
            .as_ref()
            .unwrap()
            .models
            .profiles
            .iter()
            .next()
            .unwrap();
        let id = profile.service.clone();
        let profile_id = profile_id.clone();
        let mut config = Configuration::new(old.clone());
        config.open_form(
            Some(id.clone()),
            ServiceBackend::Custom,
            Some(profile_id.clone()),
        );
        if let Page::Form(form) = &mut config.page {
            form.fields[0] = "Edited name".to_owned().into();
            form.fields[2] = "ephemeral-key".to_owned().into();
            form.confirm_shared = true;
        }
        let mut document = old.document.clone().unwrap();
        document
            .models
            .profiles
            .get_mut(&profile_id)
            .unwrap()
            .context_window_tokens = 1048576;
        document
            .models
            .profiles
            .get_mut(&profile_id)
            .unwrap()
            .read_timeout_seconds = 111;
        let path = std::env::temp_dir().join(crate::new_runtime_id("provider-rebase"));
        std::fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load().unwrap();
        let newest = crate::model_management::ModelManagement::new(store, snapshot).view();
        std::fs::remove_file(path).unwrap();
        assert_ne!(old.version, newest.version);
        config.refresh(newest.clone());
        if let Page::Form(form) = &config.page {
            assert_eq!(form.version, old.version);
        } else {
            unreachable!()
        }
        config.receive(
            newest.clone(),
            &Err(ManagementError::Failure {
                kind: ManagementErrorKind::VersionConflict,
                message: "配置版本变化，草稿保留".into(),
            }),
        );
        assert!(matches!(
            config.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)),
            Action::Command(Command::Reload)
        ));
        config.receive(newest.clone(), &Ok(Effect::Reloaded));
        let Page::Form(form) = &config.page else {
            unreachable!()
        };
        assert_eq!(form.version, newest.version);
        assert_eq!(form.fields[0].text, "Edited name");
        assert_eq!(form.fields[2].text, "ephemeral-key");
        assert_eq!(form.fields[5].text, "1048576");
        assert!(!form.edit().unwrap().service.confirm_shared);
        assert_eq!(
            form.edit().unwrap().model.unwrap().1.read_timeout_seconds,
            111
        );
    }
    #[test]
    fn configured_check_stays_green_when_selected_and_old_probe_result_is_hidden() {
        let mut config = Configuration::new(view());
        config.selected = config
            .providers()
            .iter()
            .position(|p| p.id.is_some())
            .unwrap();
        let terminal = draw(&mut config, 76, 20);
        let check = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .find(|c| c.symbol() == "✓")
            .unwrap();
        assert_eq!(check.fg, theme::SUCCESS);
        let mut form = custom();
        let revision = form.revision;
        form.focus = 0;
        form.key(key(KeyCode::Char('x')));
        config.page = Page::Form(Box::new(form));
        config.view.draft_probe = Some(crate::model_management::DraftProbeView {
            revision,
            running: false,
            result: Some("STALE-SUCCESS".into()),
        });
        assert!(!text(&draw(&mut config, 88, 26)).contains("STALE-SUCCESS"));
    }
    #[test]
    #[ignore = "exports provider modal TestBackend buffers for reference review"]
    fn export_provider_renderings() {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/provider-review");
        std::fs::create_dir_all(&directory).unwrap();
        for (width, height) in [(120, 40), (40, 20), (22, 5)] {
            for page in ["providers", "api-key", "custom"] {
                let mut config = Configuration::new(view());
                if page == "api-key" {
                    config.open_form(None, ServiceBackend::DeepseekSdk, None);
                }
                if page == "custom" {
                    config.page = Page::Form(Box::new(custom()));
                }
                let mut terminal =
                    ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height))
                        .unwrap();
                terminal
                    .draw(|frame| {
                        let (title, w, h) = config.presentation();
                        let area = super::super::modal::area(frame.area(), w, h);
                        let inner = super::super::modal::panel(frame, area, &title);
                        config.draw(frame, inner);
                    })
                    .unwrap();
                std::fs::write(
                    directory.join(format!("{page}-{width}x{height}.txt")),
                    text(&terminal),
                )
                .unwrap();
            }
        }
    }
}
