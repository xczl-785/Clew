//! Daily model selection: drafts do not change the working model until Enter accepts a choice.

use super::{InputEditor, theme};
#[cfg(test)]
use crate::app_config::ServiceBackend;
use crate::model_management::{ModelChoice, View};
use clew::ReasoningPolicy;
use clew::i18n::{LocaleSnapshot, Text, messages};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState, Paragraph, Wrap},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
pub(super) enum Action {
    Continue,
    Close,
    Use(ModelChoice),
    Exit,
    Command(crate::model_management::Command),
}
enum Page {
    Models,
    Thinking {
        choice: ModelChoice,
        options: Vec<ReasoningPolicy>,
        selected: usize,
        label: String,
        capability: Option<crate::model_capabilities::CapabilityView>,
    },
    Problem {
        choice: ModelChoice,
        message: crate::model_runtime::ModelSelectionError,
    },
}
#[derive(Clone, PartialEq, Eq)]
enum RowTarget {
    Model(String),
    Thinking(usize),
}

pub(super) struct Selector {
    view: View,
    page: Page,
    selected_id: Option<String>,
    query: InputEditor,
    list: ListState,
    status: Text,
    list_area: Rect,
    visible_rows: Vec<Option<RowTarget>>,
    rendered_rows: Vec<Option<RowTarget>>,
    hovered: Option<RowTarget>,
    issue_index: usize,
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
            status: Text::default(),
            list_area: Rect::default(),
            visible_rows: Vec::new(),
            rendered_rows: Vec::new(),
            hovered: None,
            issue_index: 0,
        }
    }
    pub fn refresh(&mut self, view: View) {
        let previous_id = self.selected_id.clone();
        let previous_issues = self
            .view
            .rows
            .iter()
            .find(|row| Some(&row.id) == self.selected_id.as_ref())
            .map(|row| row.field_issues.clone());
        self.view = view;
        if !self
            .filtered()
            .iter()
            .any(|row| Some(&row.id) == self.selected_id.as_ref())
        {
            self.selected_id = self.filtered().first().map(|row| row.id.clone());
        }
        let current_issues = self
            .view
            .rows
            .iter()
            .find(|row| Some(&row.id) == self.selected_id.as_ref())
            .map(|row| &row.field_issues);
        if previous_id != self.selected_id || previous_issues.as_ref() != current_issues {
            self.issue_index = 0;
        } else {
            self.issue_index %= current_issues.map_or(1, |issues| issues.len().max(1));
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
                    && format!("{} {}", row.service_label, row.label)
                        .to_lowercase()
                        .contains(&query)
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| {
            (
                &a.service_label,
                &a.service_id,
                a.directory_order.unwrap_or(usize::MAX),
                &a.id,
            )
                .cmp(&(
                    &b.service_label,
                    &b.service_id,
                    b.directory_order.unwrap_or(usize::MAX),
                    &b.id,
                ))
        });
        rows
    }
    pub fn failed(
        &mut self,
        choice: ModelChoice,
        message: crate::model_runtime::ModelSelectionError,
    ) {
        self.page = Page::Problem { choice, message };
    }
    pub fn receive(
        &mut self,
        view: View,
        result: &Result<crate::model_management::Effect, crate::model_management::ManagementError>,
    ) {
        self.refresh(view);
        self.status = result
            .as_ref()
            .err()
            .map(|error| error.message())
            .unwrap_or_default();
    }
    fn missing_sdk(&self) -> Option<(String, String)> {
        let document = self.view.document.as_ref()?;
        document
            .models
            .services
            .iter()
            .find(|(id, service)| {
                !service.backend.is_custom()
                    && !document.models.profiles.values().any(|p| &p.service == *id)
            })
            .map(|(id, service)| {
                (
                    id.clone(),
                    service
                        .display_name
                        .clone()
                        .unwrap_or_else(|| service.backend.label().to_owned()),
                )
            })
    }
    fn refresh_target(&self) -> Option<(String, String)> {
        if let Some(row) = self
            .view
            .rows
            .iter()
            .find(|row| Some(&row.id) == self.selected_id.as_ref())
        {
            let service = self
                .view
                .document
                .as_ref()?
                .models
                .services
                .get(&row.service_id);
            match service.map(|service| service.backend) {
                Some(backend) if !backend.is_custom() => {
                    return Some((row.service_id.clone(), row.service_label.clone()));
                }
                _ => {}
            }
        }
        self.missing_sdk()
    }
    #[cfg(test)]
    fn issue_notice(&self) -> Option<String> {
        self.issue_notice_localized(&LocaleSnapshot::new("zh-Hans").unwrap())
    }
    fn issue_notice_localized(&self, locale: &LocaleSnapshot) -> Option<String> {
        let row = self
            .view
            .rows
            .iter()
            .find(|row| Some(&row.id) == self.selected_id.as_ref())?;
        let issues = &row.field_issues;
        if issues.is_empty() {
            return None;
        }
        let index = self.issue_index % issues.len();
        Some(locale.format(&messages::panel_field_issue(
            (index + 1) as u64,
            issues[index].summary_message(),
            issues.len() as u64,
        )))
    }
    #[cfg(test)]
    fn catalog_lifecycle(&self) -> Option<String> {
        self.catalog_lifecycle_localized(&LocaleSnapshot::new("zh-Hans").unwrap())
    }
    fn catalog_lifecycle_localized(&self, locale: &LocaleSnapshot) -> Option<String> {
        let selected = self
            .view
            .rows
            .iter()
            .find(|row| Some(&row.id) == self.selected_id.as_ref());
        if selected.is_some_and(|row| {
            self.view
                .document
                .as_ref()
                .and_then(|document| document.models.services.get(&row.service_id))
                .is_some_and(|service| service.backend.is_custom())
        }) {
            return None;
        }
        if let Some(origin) = selected.and_then(|row| row.membership_origin.as_ref()) {
            return Some(locale.format(&origin.message()));
        }
        let (id, label) = self.refresh_target()?;
        let updated = self
            .view
            .catalogs
            .get(&id)
            .and_then(|catalog| catalog.updated_at_unix_seconds);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs());
        let time = catalog_age_localized(updated, now, locale);
        let time = if selected.is_none() {
            format!("{label}：{time}")
        } else {
            time
        };
        Some(time)
    }
    #[cfg(test)]
    fn catalog_notice(&self) -> Option<String> {
        self.catalog_notice_localized(&LocaleSnapshot::new("zh-Hans").unwrap())
    }
    fn catalog_notice_localized(&self, locale: &LocaleSnapshot) -> Option<String> {
        let selected = self
            .view
            .rows
            .iter()
            .find(|row| Some(&row.id) == self.selected_id.as_ref());
        if let Some(row) = selected
            && let Some(catalog) = self.view.catalogs.get(&row.service_id)
        {
            if catalog.loading {
                return Some(
                    locale.format(&messages::panel_catalog_refreshing(&row.service_label)),
                );
            }
            if let Some(error) = &catalog.error {
                let retry = self
                    .refresh_target()
                    .is_some_and(|(id, _)| id == row.service_id);
                return Some(locale.format(&if retry {
                    messages::panel_catalog_retry_error(error, &row.service_label)
                } else {
                    messages::panel_catalog_error(error, &row.service_label)
                }));
            }
            if self
                .view
                .document
                .as_ref()
                .and_then(|document| document.models.services.get(&row.service_id))
                .is_some_and(|service| !service.backend.is_custom())
            {
                return None;
            }
        }
        let (id, label) = self.missing_sdk()?;
        Some(if let Some(catalog) = self.view.catalogs.get(&id) {
            if catalog.loading {
                locale.format(&messages::panel_catalog_fetching(&label))
            } else if let Some(error) = &catalog.error {
                locale.format(&messages::panel_catalog_retry_error(error, &label))
            } else if catalog.insufficient_models > 0 {
                locale.format(&messages::panel_catalog_small(
                    catalog.insufficient_models as u64,
                    &label,
                ))
            } else {
                locale.format(&messages::panel_catalog_empty(&label))
            }
        } else {
            locale.format(&messages::panel_catalog_unfetched(&label))
        })
    }
    pub fn search_focused(&self) -> bool {
        matches!(self.page, Page::Models)
    }

    pub fn paste(&mut self, text: &str) {
        if self.search_focused() {
            self.query.insert(&text.replace(['\r', '\n'], ""));
            self.query_changed();
        }
    }

    fn query_changed(&mut self) {
        self.selected_id = self.filtered().first().map(|row| row.id.clone());
        self.issue_index = 0;
        self.list = ListState::default();
        self.hovered = None;
        self.visible_rows.clear();
    }

    pub fn mouse(&mut self, mouse: MouseEvent) -> Action {
        let inside = self.list_area.contains((mouse.column, mouse.row).into());
        let target = if inside {
            self.visible_rows
                .get(usize::from(mouse.row - self.list_area.y))
                .cloned()
                .flatten()
        } else {
            None
        };
        match mouse.kind {
            MouseEventKind::Moved => self.hovered = target,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if inside => {
                let height = usize::from(self.list_area.height);
                if height == 0 || self.rendered_rows.is_empty() {
                    return Action::Continue;
                }
                let maximum = self.rendered_rows.len().saturating_sub(height);
                let mut offset = if mouse.kind == MouseEventKind::ScrollUp {
                    self.list.offset().saturating_sub(1)
                } else {
                    self.list.offset().saturating_add(1).min(maximum)
                };
                if !self.rendered_rows[offset..(offset + height).min(self.rendered_rows.len())]
                    .iter()
                    .any(Option::is_some)
                {
                    // A one-line viewport must skip a group title instead of getting
                    // pinned to the previous model by ListState's selection visibility.
                    offset = if mouse.kind == MouseEventKind::ScrollUp {
                        self.rendered_rows[..offset]
                            .iter()
                            .rposition(Option::is_some)
                            .unwrap_or(offset)
                    } else {
                        self.rendered_rows[offset..]
                            .iter()
                            .position(Option::is_some)
                            .map_or(offset, |index| (offset + index).min(maximum))
                    };
                }
                *self.list.offset_mut() = offset;
                self.hovered = None;
                // Ratatui keeps the selected item visible. Move the candidate only when
                // scrolling takes it out of view; wheel motion never accepts a choice.
                let current = match &self.page {
                    Page::Models => self.selected_id.clone().map(RowTarget::Model),
                    Page::Thinking { selected, .. } => Some(RowTarget::Thinking(*selected)),
                    Page::Problem { .. } => None,
                };
                let visible =
                    &self.rendered_rows[offset..(offset + height).min(self.rendered_rows.len())];
                if !visible.iter().any(|row| row.as_ref() == current.as_ref()) {
                    let target = if mouse.kind == MouseEventKind::ScrollUp {
                        visible.iter().rev().find_map(Clone::clone)
                    } else {
                        visible.iter().find_map(Clone::clone)
                    };
                    match target {
                        Some(RowTarget::Model(id)) => {
                            if self.selected_id.as_ref() != Some(&id) {
                                self.issue_index = 0;
                            }
                            self.selected_id = Some(id);
                        }
                        Some(RowTarget::Thinking(index)) => {
                            if let Page::Thinking { selected, .. } = &mut self.page {
                                *selected = index;
                            }
                        }
                        None => {}
                    }
                }
                self.visible_rows.clear();
            }
            MouseEventKind::Down(MouseButton::Left) => {
                match target {
                    Some(RowTarget::Model(id)) if self.search_focused() => {
                        if self.selected_id.as_ref() != Some(&id) {
                            self.issue_index = 0;
                        }
                        self.selected_id = Some(id)
                    }
                    Some(RowTarget::Thinking(index)) => {
                        if let Page::Thinking { selected, .. } = &mut self.page {
                            *selected = index;
                        } else {
                            return Action::Continue;
                        }
                    }
                    _ => return Action::Continue,
                }
                return self.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
            _ => {}
        }
        Action::Continue
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.hovered = None;
        self.visible_rows.clear();
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
        {
            return Action::Exit;
        }
        if key.code == KeyCode::F(6) && matches!(self.page, Page::Models) {
            if let Some(row) = self
                .view
                .rows
                .iter()
                .find(|row| Some(&row.id) == self.selected_id.as_ref())
            {
                let sdk = self
                    .view
                    .document
                    .as_ref()
                    .and_then(|document| document.models.services.get(&row.service_id))
                    .is_some_and(|service| !service.backend.is_custom());
                if sdk {
                    return Action::Command(crate::model_management::Command::UseAutomaticBudget(
                        row.id.clone(),
                    ));
                }
            }
            return Action::Continue;
        }
        if key.code == KeyCode::F(5) && matches!(self.page, Page::Models) {
            if let Some((id, _)) = self.refresh_target() {
                if self.view.catalogs.get(&id).is_some_and(|c| c.loading) {
                    return Action::Continue;
                }
                self.status.clear();
                return Action::Command(crate::model_management::Command::DiscoverService(id));
            }
            return Action::Continue;
        }
        if key.code == KeyCode::Char('u')
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && self
                .view
                .rows
                .iter()
                .any(|row| Some(&row.id) == self.selected_id.as_ref() && row.uses_chatgpt_plan)
        {
            return Action::Command(crate::model_management::Command::Siwc(
                crate::siwc_management::AccountCommand::ManageUsage,
            ));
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
                KeyCode::Esc => {
                    if self.query.text.is_empty() {
                        return Action::Close;
                    }
                    self.query.clear();
                    self.query_changed();
                }
                KeyCode::PageUp | KeyCode::PageDown => {
                    let count = self
                        .view
                        .rows
                        .iter()
                        .find(|row| Some(&row.id) == self.selected_id.as_ref())
                        .map_or(0, |row| row.field_issues.len());
                    if count > 0 {
                        self.issue_index = if key.code == KeyCode::PageDown {
                            (self.issue_index % count + 1) % count
                        } else {
                            (self.issue_index % count + count - 1) % count
                        };
                    }
                }
                KeyCode::Up | KeyCode::Down => {
                    self.issue_index = 0;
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
                        self.status.clear();
                        return Action::Continue;
                    };
                    if let Some(error) = row.unavailable {
                        self.status = error.into();
                        return Action::Continue;
                    }
                    let choice = ModelChoice {
                        profile: row.id.clone(),
                        version: self.view.version.clone(),
                        reasoning: row.working_reasoning.clone(),
                        new_thread: false,
                    };
                    let capability = self.view.capabilities.get(&row.id);
                    if row.protocol == "anthropic_messages" {
                        // The native adapter and both settings surfaces share
                        // the same reasoning policies for the exact model.
                        let options = capability
                            .zip(
                                self.view
                                    .document
                                    .as_ref()
                                    .and_then(|d| d.models.profiles.get(&row.id)),
                            )
                            .map_or_else(
                                || vec![ReasoningPolicy::ServiceDefault],
                                |(cap, profile)| {
                                    cap.native_anthropic_policies(profile.max_output_tokens)
                                },
                            );
                        if options.as_slice() == [ReasoningPolicy::ServiceDefault]
                            && choice.reasoning == ReasoningPolicy::ServiceDefault
                        {
                            return Action::Use(choice);
                        }
                        let selected = options
                            .iter()
                            .position(|policy| *policy == choice.reasoning)
                            .or_else(|| {
                                options
                                    .iter()
                                    .position(|policy| *policy == ReasoningPolicy::ServiceDefault)
                            })
                            .unwrap_or(0);
                        self.list = ListState::default();
                        self.page = Page::Thinking {
                            choice,
                            options,
                            selected,
                            label: format!("{} · {}", row.service_label, row.label),
                            capability: capability.cloned(),
                        };
                        return Action::Continue;
                    }
                    if row.reasoning_available {
                        let sdk_model = self.view.document.as_ref().and_then(|document| {
                            let profile = document.models.profiles.get(&row.id)?;
                            let provider = document.models.services[&row.service_id]
                                .backend
                                .provider()?;
                            Some((provider, profile.model.as_str()))
                        });
                        let mimo_toggle = row.protocol == "responses"
                            && self
                                .view
                                .document
                                .as_ref()
                                .and_then(|document| document.models.services.get(&row.service_id))
                                .is_some_and(|service| {
                                    matches!(
                                        service.backend,
                                        crate::app_config::ServiceBackend::MimoApiSdk
                                            | crate::app_config::ServiceBackend::MimoTokenPlanSdk
                                    )
                                });
                        let google_native = row.protocol == "gemini_generate_content";
                        let native_reasoning =
                            (google_native || row.uses_chatgpt_plan || row.protocol == "responses")
                                && !mimo_toggle;
                        let custom_responses = row.protocol == "responses"
                            && self
                                .view
                                .document
                                .as_ref()
                                .and_then(|document| document.models.services.get(&row.service_id))
                                .is_some_and(|service| service.backend.is_custom());
                        let mut options = if native_reasoning {
                            vec![ReasoningPolicy::ServiceDefault]
                        } else {
                            vec![
                                ReasoningPolicy::Off,
                                ReasoningPolicy::ServiceDefault,
                                ReasoningPolicy::Enabled { effort: None },
                            ]
                        };
                        if let Some(capability) = capability
                            && !mimo_toggle
                        {
                            if native_reasoning
                                && capability.levels.iter().any(|level| level == "none")
                            {
                                options.insert(0, ReasoningPolicy::Off);
                            }
                            options.extend(
                                capability
                                    .levels
                                    .iter()
                                    .filter(|level| {
                                        if native_reasoning || sdk_model.is_some() {
                                            level.as_str() != "none"
                                        } else {
                                            matches!(level.as_str(), "low" | "high" | "max")
                                        }
                                    })
                                    .map(|level| ReasoningPolicy::Enabled {
                                        effort: Some(level.clone()),
                                    }),
                            );
                        }
                        if native_reasoning
                            && !google_native
                            && capability.is_none_or(|capability| capability.levels.is_empty())
                            && !options.contains(&choice.reasoning)
                        {
                            // Unknown capability is not evidence that the existing policy is unsupported.
                            options.push(choice.reasoning.clone());
                        }
                        if custom_responses
                            && capability.is_none_or(|capability| capability.levels.is_empty())
                        {
                            // Explicit manual choices are not advertised model capabilities.
                            for level in crate::app_config::RESPONSES_REASONING_LEVELS {
                                let policy = if *level == "none" {
                                    ReasoningPolicy::Off
                                } else {
                                    ReasoningPolicy::Enabled {
                                        effort: Some((*level).to_owned()),
                                    }
                                };
                                if !options.contains(&policy) {
                                    options.push(policy);
                                }
                            }
                        }
                        if google_native
                            && let Some(profile) = self
                                .view
                                .document
                                .as_ref()
                                .and_then(|d| d.models.profiles.get(&row.id))
                        {
                            options.retain(|policy| {
                                capability.is_some_and(|cap| {
                                    cap.native_google_thinking(policy, profile.max_output_tokens)
                                        .is_ok()
                                })
                            });
                        }
                        if let Some((provider, model)) = sdk_model {
                            let protocol = if row.protocol == "responses" {
                                clew::ModelProtocol::Responses
                            } else {
                                clew::ModelProtocol::ChatCompletions
                            };
                            options.retain(|policy| {
                                provider.validate_reasoning(model, protocol, policy).is_ok()
                            });
                        }
                        let selected = options
                            .iter()
                            .position(|policy| *policy == choice.reasoning)
                            .unwrap_or(0);
                        self.list = ListState::default();
                        self.page = Page::Thinking {
                            choice,
                            options,
                            selected,
                            label: format!("{} · {}", row.service_label, row.label),
                            capability: capability.cloned(),
                        };
                    } else {
                        return Action::Use(choice);
                    }
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.query.insert(&ch.to_string());
                    self.query_changed();
                }
                KeyCode::Backspace
                | KeyCode::Delete
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Home
                | KeyCode::End => {
                    let old = self.query.text.clone();
                    self.query.edit_key(key.code, usize::MAX);
                    if self.query.text != old {
                        self.query_changed();
                    }
                }
                _ => {}
            },
        }
        Action::Continue
    }
    pub fn presentation_localized(&self, locale: &LocaleSnapshot) -> (String, u16, u16) {
        match &self.page {
            Page::Models => {
                let rows = self.filtered();
                let groups = rows
                    .iter()
                    .map(|row| &row.service_id)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len();
                (
                    locale.format(&messages::panel_model_title()),
                    80,
                    (rows.len() + groups + 11).min(26) as u16,
                )
            }
            Page::Thinking { options, .. } => (
                locale.format(&messages::panel_thinking_title()),
                80,
                (options.len() + 10) as u16,
            ),
            Page::Problem { .. } => (locale.format(&messages::panel_model_feedback()), 80, 16),
        }
    }
    fn model_footer(
        &self,
        locale: &LocaleSnapshot,
        width: u16,
        available: u16,
    ) -> Vec<Line<'static>> {
        let muted = Style::default().fg(theme::MUTED);
        let text = Style::default().fg(theme::TEXT);
        let clip = |value: &str| super::truncate_columns(value, width);
        let row = self
            .view
            .rows
            .iter()
            .find(|row| Some(&row.id) == self.selected_id.as_ref());
        let status = locale.text(&self.status);
        let catalog = self.catalog_notice_localized(locale);
        let memory = self
            .view
            .memory_notice
            .as_ref()
            .map(|notice| locale.text(notice));
        let notice = if !self.status.is_empty() {
            Some(status.as_str())
        } else {
            catalog.as_deref().or(memory.as_deref())
        };
        let issue = self.issue_notice_localized(locale);
        let lifecycle = self.catalog_lifecycle_localized(locale);
        let navigation = locale.format(&messages::panel_model_hint());
        let management = if row.is_some_and(|row| row.uses_chatgpt_plan) {
            Some(locale.format(&messages::panel_model_manage_usage()))
        } else if self.refresh_target().is_some() {
            Some(locale.format(&messages::panel_model_manage()))
        } else {
            None
        };
        let detail = row
            .map(|row| model_detail_localized(&self.view, row, locale))
            .unwrap_or_default();
        let actions: Vec<Line<'static>> = [Some(navigation.as_str()), management.as_deref()]
            .into_iter()
            .flatten()
            .flat_map(|line| {
                let mut rows = Vec::new();
                let mut current = String::new();
                for action in line.split("   ") {
                    if !current.is_empty()
                        && current.width() + 3 + action.width() > usize::from(width)
                    {
                        rows.push(Line::styled(clip(&current), muted));
                        current.clear();
                    }
                    if !current.is_empty() {
                        current.push_str("   ");
                    }
                    current.push_str(action);
                }
                if !current.is_empty() {
                    rows.push(Line::styled(clip(&current), muted));
                }
                rows
            })
            .collect();
        // Very short terminals keep failures visible and leave space to select a model.
        if available < 7 {
            let mut lines = Vec::new();
            let notice = notice.or(issue.as_deref());
            if usize::from(available) > actions.len() + usize::from(notice.is_some()) {
                lines.push(Line::styled(clip(&detail), text));
            }
            if let Some(notice) = notice {
                lines.push(Line::styled(
                    clip(notice),
                    Style::default().fg(theme::ACCENT),
                ));
            }
            lines.extend(actions);
            lines.truncate(usize::from(available.max(1)));
            return lines;
        }
        let mut lines = vec![
            Line::styled("─".repeat(usize::from(width)), muted),
            Line::styled(clip(&detail), text.add_modifier(Modifier::BOLD)),
        ];
        let details = row
            .and_then(|row| {
                self.view
                    .document
                    .as_ref()?
                    .models
                    .profiles
                    .get(&row.id)
                    .map(|profile| row.capacity.detail_rows_localized(profile, locale))
            })
            .unwrap_or_default();
        let label_columns = details
            .iter()
            .map(|(label, _)| label.width())
            .max()
            .unwrap_or(0)
            + 2;
        let cell = |label: &str, value: &str, columns: u16| {
            let label = format!(
                "{label}{}",
                " ".repeat(label_columns.saturating_sub(label.width()))
            );
            let label_width = label.width().min(usize::from(columns));
            let value = super::truncate_columns(value, columns.saturating_sub(label_width as u16));
            vec![
                Span::styled(super::truncate_columns(&label, columns), muted),
                Span::styled(value, text),
            ]
        };
        let paired = width >= 64;
        if paired {
            let left = width / 2;
            for pair in details.chunks(2) {
                let mut spans = cell(&pair[0].0, &pair[0].1, left.saturating_sub(2));
                let used: usize = spans.iter().map(|span| span.content.width()).sum();
                spans.push(Span::raw(
                    " ".repeat(usize::from(left).saturating_sub(used)),
                ));
                if let Some((label, value)) = pair.get(1) {
                    spans.extend(cell(label, value, width - left));
                }
                lines.push(Line::from(spans));
            }
        } else {
            for (label, value) in details {
                lines.push(Line::from(cell(&label, &value, width)));
            }
        }
        // Reserve the bottom rows for actions; notices outrank metadata when space is tight.
        let action_rows = actions.len();
        let required_notice = usize::from(notice.is_some() || issue.is_some());
        lines.truncate(usize::from(available).saturating_sub(action_rows + required_notice));
        let room = usize::from(available).saturating_sub(lines.len() + action_rows);
        let notices = [notice, issue.as_deref(), lifecycle.as_deref()];
        for value in notices.into_iter().flatten().take(room) {
            lines.push(Line::styled(clip(value), muted));
        }
        lines.extend(actions);
        lines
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
        self.visible_rows.clear();
        self.list_area = Rect::default();
        match &self.page {
            Page::Models => {
                let header = Rect::new(
                    area.x,
                    area.y,
                    area.width,
                    area.height.min(if area.height >= 7 { 2 } else { 1 }),
                );
                draw_search_localized(frame, header, &self.query, locale);
                let footer_lines = self.model_footer(
                    locale,
                    area.width,
                    area.height.saturating_sub(header.height + 3),
                );
                let footer_height =
                    (footer_lines.len() as u16).min(area.height.saturating_sub(header.height));
                let body = Rect::new(
                    area.x,
                    header.bottom(),
                    area.width,
                    area.height.saturating_sub(header.height + footer_height),
                );
                let rows = self.filtered();
                let mut items = Vec::new();
                let mut targets = Vec::new();
                let mut group = None;
                let mut selected = None;
                for row in rows {
                    if group.as_ref() != Some(&row.service_id) {
                        items.push(
                            ListItem::new(format!("── {} ──", row.service_label))
                                .style(Style::default().fg(theme::ACCENT)),
                        );
                        targets.push(None);
                        group = Some(row.service_id.clone());
                    }
                    if Some(&row.id) == self.selected_id.as_ref() {
                        selected = Some(items.len());
                    }
                    let target = RowTarget::Model(row.id.clone());
                    let style = if self.hovered.as_ref() == Some(&target) {
                        Style::default().bg(theme::SELECTED)
                    } else {
                        Style::default()
                    };
                    targets.push(Some(target));
                    items.push(
                        ListItem::new(format!(
                            "{} {}{}{}",
                            if row.current { "✓" } else { " " },
                            row.label,
                            if row.uses_chatgpt_plan {
                                format!(" {}", locale.format(&messages::panel_tag_chatgpt()))
                            } else {
                                String::new()
                            },
                            if row.metadata.refusal_for(&row.protocol).is_some() {
                                format!(" {}", locale.format(&messages::panel_tag_inapplicable()))
                            } else if row.unavailable.is_some() {
                                format!(" {}", locale.format(&messages::panel_tag_credentials()))
                            } else if row.current
                                && row.metadata.applicability_for(&row.protocol)
                                    == crate::model_metadata::Support::Unknown
                            {
                                format!(
                                    " {} {}",
                                    locale.format(&messages::panel_tag_current()),
                                    locale.format(&messages::panel_tag_unconfirmed())
                                )
                            } else if row.current {
                                format!(" {}", locale.format(&messages::panel_tag_current()))
                            } else if row.metadata.applicability_for(&row.protocol)
                                == crate::model_metadata::Support::Unknown
                            {
                                format!(" {}", locale.format(&messages::panel_tag_unconfirmed()))
                            } else {
                                String::new()
                            }
                        ))
                        .style(style),
                    );
                }
                if items.is_empty() {
                    items.push(
                        ListItem::new(locale.format(&messages::panel_model_no_match()))
                            .style(Style::default().fg(theme::MUTED)),
                    );
                }
                self.list.select(selected);
                frame.render_stateful_widget(
                    List::new(items)
                        .highlight_style(Style::default().fg(theme::TEXT).bg(theme::SELECTED)),
                    body,
                    &mut self.list,
                );
                self.list_area = body;
                self.rendered_rows = targets;
                self.visible_rows = self
                    .rendered_rows
                    .iter()
                    .skip(self.list.offset())
                    .take(usize::from(body.height))
                    .cloned()
                    .collect();
                frame.render_widget(
                    Paragraph::new(footer_lines),
                    Rect::new(area.x, body.bottom(), area.width, footer_height),
                );
            }
            Page::Thinking {
                label,
                capability,
                options,
                selected,
                ..
            } => {
                let header = Rect::new(
                    area.x,
                    area.y,
                    area.width,
                    area.height.saturating_sub(2).min(3),
                );
                frame.render_widget(
                    Paragraph::new(format!(
                        "{label}\n{}",
                        capability.as_ref().map_or_else(
                            || locale.format(&messages::panel_capability_unknown()),
                            |c| locale.format(&c.message())
                        )
                    ))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(theme::MUTED)),
                    header,
                );
                let footer_height = area.height.saturating_sub(header.height).min(1);
                let body = Rect::new(
                    area.x,
                    header.bottom(),
                    area.width,
                    area.height.saturating_sub(header.height + footer_height),
                );
                self.list.select(Some(*selected));
                frame.render_stateful_widget(
                    List::new(
                        options
                            .iter()
                            .enumerate()
                            .map(|(index, policy)| {
                                let style = if self.hovered == Some(RowTarget::Thinking(index)) {
                                    Style::default().bg(theme::SELECTED)
                                } else {
                                    Style::default()
                                };
                                ListItem::new(format!(
                                    "  {}",
                                    policy_label_localized(policy, locale)
                                ))
                                .style(style)
                            })
                            .collect::<Vec<_>>(),
                    )
                    .highlight_style(Style::default().fg(theme::TEXT).bg(theme::SELECTED)),
                    body,
                    &mut self.list,
                );
                self.list_area = body;
                self.rendered_rows = (0..options.len())
                    .map(|index| Some(RowTarget::Thinking(index)))
                    .collect();
                self.visible_rows = self
                    .rendered_rows
                    .iter()
                    .skip(self.list.offset())
                    .take(usize::from(body.height))
                    .cloned()
                    .collect();
                frame.render_widget(
                    Paragraph::new(if area.width >= 50 {
                        locale.format(&messages::panel_thinking_hint_long())
                    } else {
                        locale.format(&messages::panel_thinking_hint())
                    })
                    .style(Style::default().fg(theme::MUTED)),
                    Rect::new(area.x, body.bottom(), area.width, footer_height),
                );
            }
            Page::Problem { message, .. } => frame.render_widget(
                Paragraph::new(locale.format(&messages::panel_model_problem(message.message())))
                    .wrap(Wrap { trim: false }),
                area,
            ),
        }
    }
}
#[cfg(test)]
fn catalog_age(updated: Option<u64>, now: Option<u64>) -> String {
    catalog_age_localized(updated, now, &LocaleSnapshot::new("zh-Hans").unwrap())
}
fn catalog_age_localized(
    updated: Option<u64>,
    now: Option<u64>,
    locale: &LocaleSnapshot,
) -> String {
    let Some(updated) = updated else {
        return locale.format(&messages::panel_catalog_time_unknown());
    };
    let Some(age) = now.and_then(|now| now.checked_sub(updated)) else {
        return locale.format(&messages::panel_catalog_clock());
    };
    locale.format(&if age < 60 {
        messages::panel_catalog_seconds(age)
    } else if age < 3600 {
        messages::panel_catalog_minutes(age / 60)
    } else if age < 86400 {
        messages::panel_catalog_hours(age / 3600)
    } else {
        messages::panel_catalog_days(age / 86400)
    })
}

// Keep the editing cursor inside a single visible row; measure terminal columns, not UTF-8 bytes.
pub(super) fn draw_search_localized(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    query: &InputEditor,
    locale: &LocaleSnapshot,
) {
    draw_search_with_hint_localized(
        frame,
        area,
        query,
        &locale.format(&messages::panel_model_search()),
        locale,
    );
}
pub(super) fn draw_search_with_hint_localized(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    query: &InputEditor,
    placeholder: &str,
    locale: &LocaleSnapshot,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let prefix = locale.format(&messages::panel_search_prefix());
    let prefix_width = prefix
        .width()
        .min(usize::from(area.width.saturating_sub(1)));
    frame.render_widget(
        Paragraph::new(prefix.as_str()).style(Style::default().fg(theme::MUTED)),
        Rect::new(area.x, area.y, prefix_width as u16, 1),
    );
    let width = usize::from(area.width) - prefix_width;
    let cursor_column = query.text[..query.cursor_byte].width();
    let minimum_start = cursor_column.saturating_sub(width.saturating_sub(1));
    let mut start_byte = 0;
    let mut start_column = 0;
    for (byte, ch) in query.text.char_indices() {
        if start_column >= minimum_start {
            break;
        }
        start_column += UnicodeWidthChar::width(ch).unwrap_or(0);
        start_byte = byte + ch.len_utf8();
    }
    let text = if query.text.is_empty() {
        placeholder
    } else {
        &query.text[start_byte..]
    };
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(if query.text.is_empty() {
            theme::MUTED
        } else {
            theme::TEXT
        })),
        Rect::new(area.x + prefix_width as u16, area.y, width as u16, 1),
    );
    frame.set_cursor_position((
        area.x + prefix_width as u16 + cursor_column.saturating_sub(start_column) as u16,
        area.y,
    ));
}

#[cfg(test)]
fn model_detail(view: &View, row: &crate::model_management::ModelRow) -> String {
    model_detail_localized(view, row, &LocaleSnapshot::new("zh-Hans").unwrap())
}
fn model_detail_localized(
    view: &View,
    row: &crate::model_management::ModelRow,
    locale: &LocaleSnapshot,
) -> String {
    let protocol = view
        .document
        .as_ref()
        .and_then(|d| {
            let profile = d.models.profiles.get(&row.id)?;
            let service = d.models.services.get(&profile.service)?;
            Some(profile.effective_protocol_label(service).to_owned())
        })
        .unwrap_or_else(|| locale.format(&messages::panel_protocol_unknown()));
    format!("{} · {} · {protocol}", row.label, row.service_label)
}

fn policy_label_localized(policy: &ReasoningPolicy, locale: &LocaleSnapshot) -> String {
    match policy {
        ReasoningPolicy::Off => locale.format(&messages::panel_policy_off()),
        ReasoningPolicy::ServiceDefault => locale.format(&messages::panel_policy_service()),
        ReasoningPolicy::Enabled { effort: None } => {
            locale.format(&messages::panel_policy_default())
        }
        ReasoningPolicy::Enabled {
            effort: Some(effort),
        } => locale.format(&messages::panel_policy_level(effort)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sol_footer_separates_budget_modes_and_actions_in_three_locales() {
        let mut view = view();
        view.rows.truncate(1);
        let row = &mut view.rows[0];
        row.label = "gpt-6.1-sol".into();
        row.service_label = "OpenAI SDK".into();
        let id = row.id.clone();
        let service = row.service_id.clone();
        row.capacity.context = Some(1_050_000);
        row.capacity.output = Some(128_000);
        row.capacity.context_origin = crate::model_budget::CapacityOrigin::Official;
        row.capacity.output_origin = crate::model_budget::CapacityOrigin::Official;
        let doc = view.document.as_mut().unwrap();
        doc.models.services.get_mut(&service).unwrap().backend =
            crate::app_config::ServiceBackend::OpenaiSdk;
        let profile = doc.models.profiles.get_mut(&id).unwrap();
        profile.protocol = "responses".into();
        profile.context_window_tokens = 1_050_000;
        profile.max_output_tokens = 8192;
        profile.compact_threshold_tokens = 833_446;
        profile.context_mode = crate::app_config::BudgetMode::Auto;
        profile.compact_threshold_mode = crate::app_config::BudgetMode::Auto;
        profile.automatic_context_origin = crate::model_budget::CapacityOrigin::Official;
        for language in ["zh-Hans", "zh-Hant", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let mut selector = Selector::new(view.clone());
            for width in [21, 80] {
                let lines = selector.model_footer(&locale, width, 6);
                let text = lines
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(text.contains("F5"));
                assert!(text.contains("F6"));
                assert!(text.contains("Esc"));
                assert!(lines.len() <= 6);
                assert!(lines.iter().all(|line| line.width() <= usize::from(width)));
            }
            for width in [40, 80] {
                let lines = selector.model_footer(&locale, width, 18);
                let text = lines
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(text.contains("1.05M"));
                assert!(text.contains("833K"));
                assert!(text.contains("128K"));
                assert!(text.contains("F5"));
                assert!(text.contains("F6"));
                assert!(text.contains("Esc"));
                assert!(lines.iter().all(|line| line.width() <= usize::from(width)));
                let mut terminal =
                    ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 26)).unwrap();
                terminal
                    .draw(|frame| selector.draw_localized(frame, frame.area(), &locale))
                    .unwrap();
                if language == "zh-Hans" && width == 80 {
                    let buffer = terminal.backend().buffer();
                    let mut rows = Vec::new();
                    for y in 0..26 {
                        let mut line = String::new();
                        let mut x = 0;
                        while x < width {
                            let symbol = buffer[(x, y)].symbol();
                            line.push_str(symbol);
                            x += symbol.width().max(1) as u16;
                        }
                        rows.push(line);
                    }
                    let rendered = rows.join("\n");
                    for marker in ["1.05M", "833K", "128K", "F5", "F6", "Esc"] {
                        assert!(
                            rendered.contains(marker),
                            "missing rendered footer marker {marker}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn f6_adopts_automatic_budget_for_the_selected_sdk_only() {
        let mut view = view();
        let id = view.rows[0].id.clone();
        let service = view.rows[0].service_id.clone();
        let mut selector = Selector::new(view.clone());
        selector.selected_id = Some(id.clone());
        assert!(matches!(selector.key(key(KeyCode::F(6))), Action::Continue));
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut(&service)
            .unwrap()
            .backend = crate::app_config::ServiceBackend::OpenaiSdk;
        let mut selector = Selector::new(view);
        selector.selected_id = Some(id.clone());
        assert!(
            matches!(selector.key(key(KeyCode::F(6))), Action::Command(crate::model_management::Command::UseAutomaticBudget(profile)) if profile == id)
        );
    }

    #[test]
    fn mimo_responses_selector_has_toggle_without_effort_strengths() {
        for backend in [
            crate::app_config::ServiceBackend::MimoApiSdk,
            crate::app_config::ServiceBackend::MimoTokenPlanSdk,
        ] {
            let mut view = view();
            view.document
                .as_mut()
                .unwrap()
                .models
                .services
                .get_mut("deepseek")
                .unwrap()
                .backend = backend;
            view.document
                .as_mut()
                .unwrap()
                .models
                .profiles
                .get_mut("deepseek")
                .unwrap()
                .model = "mimo-v2.6-pro".into();
            let row = view
                .rows
                .iter_mut()
                .find(|row| row.id == "deepseek")
                .unwrap();
            row.protocol = "responses".into();
            row.reasoning_available = true;
            row.working_reasoning = ReasoningPolicy::Off;
            view.capabilities.get_mut("deepseek").unwrap().levels = ["none", "low", "high"]
                .into_iter()
                .map(str::to_owned)
                .collect();
            let mut selector = Selector::new(view);
            selector.selected_id = Some("deepseek".into());
            selector.key(key(KeyCode::Enter));
            let Page::Thinking {
                options, selected, ..
            } = &selector.page
            else {
                panic!("MiMo toggle options");
            };
            assert_eq!(options[*selected], ReasoningPolicy::Off);
            assert_eq!(
                options,
                &[
                    ReasoningPolicy::Off,
                    ReasoningPolicy::ServiceDefault,
                    ReasoningPolicy::Enabled { effort: None }
                ]
            );
        }
    }

    #[test]
    fn deepseek_responses_selector_keeps_native_off_and_provider_efforts() {
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::DeepseekSdk;
        view.document
            .as_mut()
            .unwrap()
            .models
            .profiles
            .get_mut("deepseek")
            .unwrap()
            .model = "deepseek-v4-pro".into();
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.protocol = "responses".into();
        row.reasoning_available = true;
        row.working_reasoning = ReasoningPolicy::Off;
        view.capabilities.get_mut("deepseek").unwrap().levels = ["none", "low", "high", "max"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        selector.key(key(KeyCode::Enter));
        let Page::Thinking {
            options, selected, ..
        } = &selector.page
        else {
            panic!("DeepSeek Responses thinking options");
        };
        assert_eq!(options[*selected], ReasoningPolicy::Off);
        assert_eq!(
            options,
            &[
                ReasoningPolicy::Off,
                ReasoningPolicy::ServiceDefault,
                ReasoningPolicy::Enabled {
                    effort: Some("low".into())
                },
                ReasoningPolicy::Enabled {
                    effort: Some("high".into())
                },
                ReasoningPolicy::Enabled {
                    effort: Some("max".into())
                },
            ]
        );
    }

    #[test]
    fn openai_responses_selector_uses_native_levels_and_preserves_unknown_policy() {
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::OpenaiSdk;
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.protocol = "responses".to_owned();
        row.reasoning_available = true;
        row.working_reasoning = ReasoningPolicy::Off;
        view.capabilities.get_mut("deepseek").unwrap().levels = vec![
            "low".into(),
            "medium".into(),
            "high".into(),
            "xhigh".into(),
            "max".into(),
        ];
        let mut selector = Selector::new(view.clone());
        selector.selected_id = Some("deepseek".into());
        selector.key(key(KeyCode::Enter));
        let Page::Thinking {
            options, selected, ..
        } = &selector.page
        else {
            panic!("thinking options")
        };
        assert!(!options.contains(&ReasoningPolicy::Off));
        assert!(options.contains(&ReasoningPolicy::Enabled {
            effort: Some("medium".into())
        }));
        assert!(options.contains(&ReasoningPolicy::Enabled {
            effort: Some("xhigh".into())
        }));
        assert_eq!(options[*selected], ReasoningPolicy::ServiceDefault);

        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.reasoning_available = false;
        row.working_reasoning = ReasoningPolicy::ServiceDefault;
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
            panic!("preserved selection")
        };
        assert_eq!(choice.reasoning, ReasoningPolicy::ServiceDefault);
    }

    #[test]
    fn official_reference_membership_displays_source_instead_of_live_directory_age() {
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::GlmSdk;
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.membership_origin = Some(crate::model_facts::EvidenceOrigin::OfficialReference {
            url: "https://docs.bigmodel.cn/glm-5.3".into(),
            reviewed: "2026-11-09".into(),
        });
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let source = selector.catalog_lifecycle_localized(&locale).unwrap();
            assert!(source.contains("2026-11-09"));
            assert!(source.contains("https://docs.bigmodel.cn/glm-5.3"));
        }
    }

    #[test]
    fn glm_minimax_sdk_forced_thinking_exposes_real_efforts_without_off() {
        for (backend, model, levels) in [
            ("glm_sdk", "glm-5.3", vec!["low", "high", "max"]),
            (
                "minimax_sdk",
                "MiniMax-M3.1-Flash",
                vec!["low", "medium", "high", "xhigh", "max"],
            ),
        ] {
            let mut view = view();
            let document = view.document.as_mut().unwrap();
            document
                .models
                .services
                .get_mut("deepseek")
                .unwrap()
                .backend = serde_json::from_value(serde_json::json!(backend)).unwrap();
            document.models.profiles.get_mut("deepseek").unwrap().model = model.into();
            let row = view
                .rows
                .iter_mut()
                .find(|row| row.id == "deepseek")
                .unwrap();
            row.protocol = "chat_completions".into();
            row.reasoning_available = true;
            row.working_reasoning = ReasoningPolicy::ServiceDefault;
            view.capabilities.get_mut("deepseek").unwrap().levels =
                levels.iter().map(|s| (*s).to_owned()).collect();
            let mut selector = Selector::new(view);
            selector.selected_id = Some("deepseek".into());
            selector.key(key(KeyCode::Enter));
            let Page::Thinking { options, .. } = &selector.page else {
                panic!("SDK thinking options")
            };
            assert!(!options.contains(&ReasoningPolicy::Off));
            for level in levels {
                assert!(options.contains(&ReasoningPolicy::Enabled {
                    effort: Some(level.into())
                }));
            }
        }
    }

    #[test]
    fn minimax_m3_sdk_keeps_toggle_and_uses_reported_efforts() {
        let mut view = view();
        let document = view.document.as_mut().unwrap();
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::MinimaxSdk;
        document.models.profiles.get_mut("deepseek").unwrap().model = "MiniMax-M3".into();
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.protocol = "chat_completions".into();
        row.reasoning_available = true;
        row.working_reasoning = ReasoningPolicy::ServiceDefault;
        view.capabilities.get_mut("deepseek").unwrap().levels =
            vec!["medium".into(), "xhigh".into()];
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        selector.key(key(KeyCode::Enter));
        let Page::Thinking { options, .. } = &selector.page else {
            panic!("MiniMax M3 thinking options")
        };
        assert_eq!(
            options,
            &[
                ReasoningPolicy::Off,
                ReasoningPolicy::ServiceDefault,
                ReasoningPolicy::Enabled { effort: None },
                ReasoningPolicy::Enabled {
                    effort: Some("medium".into())
                },
                ReasoningPolicy::Enabled {
                    effort: Some("xhigh".into())
                }
            ]
        );
    }

    #[test]
    fn kimi_sdk_forced_reasoning_uses_only_verified_efforts() {
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::KimiSdk;
        view.document
            .as_mut()
            .unwrap()
            .models
            .profiles
            .get_mut("deepseek")
            .unwrap()
            .model = "kimi-k3.1-pro".into();
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.protocol = "responses".into();
        row.reasoning_available = true;
        row.working_reasoning = ReasoningPolicy::ServiceDefault;
        view.capabilities.get_mut("deepseek").unwrap().levels =
            vec!["low".into(), "high".into(), "max".into()];
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        selector.key(key(KeyCode::Enter));
        let Page::Thinking { options, .. } = &selector.page else {
            panic!("Kimi thinking options")
        };
        assert_eq!(
            options,
            &[
                ReasoningPolicy::ServiceDefault,
                ReasoningPolicy::Enabled {
                    effort: Some("low".into())
                },
                ReasoningPolicy::Enabled {
                    effort: Some("high".into())
                },
                ReasoningPolicy::Enabled {
                    effort: Some("max".into())
                },
            ]
        );
    }

    #[test]
    fn opencode_go_unknown_reasoning_offers_only_service_default() {
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::OpencodeGo;
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.protocol = "responses".into();
        row.reasoning_available = true;
        row.working_reasoning = ReasoningPolicy::ServiceDefault;
        view.capabilities
            .get_mut("deepseek")
            .unwrap()
            .levels
            .clear();
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        selector.key(key(KeyCode::Enter));
        let Page::Thinking {
            options, selected, ..
        } = &selector.page
        else {
            panic!("Go thinking options")
        };
        assert_eq!(options, &[ReasoningPolicy::ServiceDefault]);
        assert_eq!(*selected, 0);
    }

    #[test]
    fn unknown_chat_capability_preserves_enabled_policy_without_inventing_options() {
        let mut view = view();
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.reasoning_available = false;
        row.working_reasoning = ReasoningPolicy::Enabled {
            effort: Some("high".into()),
        };
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
            panic!("preserved policy")
        };
        assert_eq!(
            choice.reasoning,
            ReasoningPolicy::Enabled {
                effort: Some("high".into())
            }
        );
    }

    #[test]
    fn unknown_openai_capability_offers_default_and_retains_existing_unconfirmed_effort() {
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::OpenaiSdk;
        let row = view
            .rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap();
        row.protocol = "responses".into();
        row.reasoning_available = true;
        row.working_reasoning = ReasoningPolicy::Enabled {
            effort: Some("medium".into()),
        };
        view.capabilities
            .get_mut("deepseek")
            .unwrap()
            .levels
            .clear();
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        selector.key(key(KeyCode::Enter));
        let Page::Thinking {
            options, selected, ..
        } = &selector.page
        else {
            panic!("unknown options")
        };
        assert_eq!(options.len(), 2);
        assert!(options.contains(&ReasoningPolicy::ServiceDefault));
        assert_eq!(
            options[*selected],
            ReasoningPolicy::Enabled {
                effort: Some("medium".into())
            }
        );
    }

    #[test]
    fn native_anthropic_selector_uses_shared_effort_evidence_and_preserves_model_id() {
        use crate::app_config::ServiceBackend;
        use crate::model_facts::AnthropicThinkingModes;

        for backend in [ServiceBackend::AnthropicSdk, ServiceBackend::Custom] {
            let mut state = view();
            let row = state
                .rows
                .iter_mut()
                .find(|row| row.id == "deepseek")
                .unwrap();
            row.protocol = "anthropic_messages".into();
            row.reasoning_available = true;
            row.working_reasoning = ReasoningPolicy::ServiceDefault;
            let profile_id = row.id.clone();
            let doc = state.document.as_mut().unwrap();
            doc.models
                .services
                .get_mut(&row.service_id)
                .unwrap()
                .backend = backend;
            doc.models.profiles.get_mut(&profile_id).unwrap().protocol =
                "anthropic_messages".into();
            let cap = state.capabilities.get_mut(&profile_id).unwrap();
            cap.available = true;
            cap.levels = vec!["high".into()];
            cap.anthropic_thinking = Some(AnthropicThinkingModes {
                adaptive: Some(true),
                enabled: None,
                disabled: Some(false),
            });
            cap.catalog_denies_thinking = false;
            let chosen = ReasoningPolicy::Enabled {
                effort: Some("high".into()),
            };
            let mut selector = Selector::new(state);
            selector.selected_id = Some(profile_id.clone());
            assert!(matches!(
                selector.key(key(KeyCode::Enter)),
                Action::Continue
            ));
            let Page::Thinking {
                options, selected, ..
            } = &selector.page
            else {
                panic!("choose the verified native thinking setting");
            };
            assert_eq!(options[*selected], ReasoningPolicy::ServiceDefault);
            assert_eq!(
                options.as_slice(),
                [
                    ReasoningPolicy::ServiceDefault,
                    ReasoningPolicy::Enabled { effort: None },
                    chosen.clone(),
                ]
            );
            selector.key(key(KeyCode::Down));
            selector.key(key(KeyCode::Down));
            let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
                panic!("selection must dispatch the shared model choice");
            };
            assert_eq!(choice.profile, profile_id);
            assert_eq!(choice.reasoning, chosen);
        }
    }

    #[test]
    fn unknown_native_anthropic_thinking_uses_service_default_without_inventing_options() {
        let mut state = view();
        let row = &mut state.rows[0];
        row.protocol = "anthropic_messages".into();
        row.reasoning_available = true;
        row.working_reasoning = ReasoningPolicy::ServiceDefault;
        let profile_id = row.id.clone();
        let cap = state.capabilities.get_mut(&profile_id).unwrap();
        cap.anthropic_thinking = None;
        cap.levels = vec!["high".into()]; // Generic hints do not establish a mode.
        let mut selector = Selector::new(state);
        selector.selected_id = Some(profile_id.clone());
        let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
            panic!("unknown Anthropic modes permit service-default selection only");
        };
        assert_eq!(choice.profile, profile_id);
        assert_eq!(choice.reasoning, ReasoningPolicy::ServiceDefault);
    }

    #[test]
    fn custom_responses_selector_offers_unverified_standard_choices_only_when_levels_unknown() {
        for levels in [Vec::<String>::new(), vec!["medium".into(), "high".into()]] {
            let mut view = view();
            let row = &mut view.rows[0];
            row.protocol = "responses".into();
            row.uses_chatgpt_plan = false;
            row.reasoning_available = true;
            row.working_reasoning = ReasoningPolicy::ServiceDefault;
            let id = row.id.clone();
            let service_id = row.service_id.clone();
            view.document
                .as_mut()
                .unwrap()
                .models
                .services
                .get_mut(&service_id)
                .unwrap()
                .backend = crate::app_config::ServiceBackend::Custom;
            view.capabilities.insert(
                id.clone(),
                crate::model_capabilities::CapabilityView {
                    available: true,
                    levels: levels.clone(),
                    default_level: None,
                    source: "test".into(),
                    note: None,
                    google_thinking: None,
                    anthropic_thinking: None,
                    catalog_denies_thinking: false,
                },
            );
            let mut selector = Selector::new(view);
            selector.selected_id = Some(id);
            selector.key(key(KeyCode::Enter));
            let Page::Thinking { options, .. } = &selector.page else {
                panic!("thinking selection")
            };
            assert!(options.contains(&ReasoningPolicy::ServiceDefault));
            assert_eq!(options.contains(&ReasoningPolicy::Off), levels.is_empty());
            assert!(options.contains(&ReasoningPolicy::Enabled {
                effort: Some("medium".into())
            }));
            assert_eq!(
                options.contains(&ReasoningPolicy::Enabled {
                    effort: Some("xhigh".into())
                }),
                levels.is_empty()
            );
            assert!(!options.contains(&ReasoningPolicy::Enabled { effort: None }));
        }
    }

    #[test]
    fn siwc_thinking_uses_actual_efforts_and_never_invents_off() {
        for levels in [vec!["low", "medium", "high", "xhigh"], vec!["none", "high"]] {
            let mut view = view();
            let row = &mut view.rows[0];
            row.uses_chatgpt_plan = true;
            row.reasoning_available = true;
            row.working_reasoning = ReasoningPolicy::ServiceDefault;
            let id = row.id.clone();
            view.capabilities.insert(
                id.clone(),
                crate::model_capabilities::CapabilityView {
                    available: true,
                    levels: levels.iter().map(|level| level.to_string()).collect(),
                    default_level: Some("high".to_owned()),
                    source: "当前账号目录".into(),
                    note: None,
                    google_thinking: None,
                    anthropic_thinking: None,
                    catalog_denies_thinking: false,
                },
            );
            let mut selector = Selector::new(view);
            selector.selected_id = Some(id);
            assert!(matches!(
                selector.key(key(KeyCode::Enter)),
                Action::Continue
            ));
            let Page::Thinking { options, .. } = &selector.page else {
                panic!("thinking selection")
            };
            assert_eq!(
                options.contains(&ReasoningPolicy::Off),
                levels.contains(&"none")
            );
            for level in levels.iter().filter(|level| **level != "none") {
                assert!(options.contains(&ReasoningPolicy::Enabled {
                    effort: Some(level.to_string())
                }));
            }
        }
        let mut view = view();
        let row = &mut view.rows[0];
        row.uses_chatgpt_plan = true;
        row.reasoning_available = false;
        row.working_reasoning = ReasoningPolicy::ServiceDefault;
        let id = row.id.clone();
        let mut selector = Selector::new(view);
        selector.selected_id = Some(id);
        assert!(matches!(
            selector.key(key(KeyCode::Enter)),
            Action::Use(ModelChoice {
                reasoning: ReasoningPolicy::ServiceDefault,
                ..
            })
        ));
    }
    #[test]
    fn siwc_models_keep_directory_order_inside_the_connection_group() {
        let mut view = view();
        let count = view.rows.len();
        for (index, row) in view.rows.iter_mut().enumerate() {
            row.service_id = "same-registration".to_owned();
            row.service_label = "ChatGPT".to_owned();
            row.uses_chatgpt_plan = true;
            row.directory_order = Some(count - index);
        }
        let expected = view.rows.last().unwrap().id.clone();
        let selector = Selector::new(view);
        assert_eq!(selector.filtered()[0].id, expected);
    }
    #[test]
    fn missing_sdk_with_only_insufficient_models_explains_why_no_profile_was_added() {
        let mut view = view();
        let document = view.document.as_mut().unwrap();
        document.models.profiles.clear();
        document.models.default_profile = None;
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::DeepseekSdk;
        view.rows.clear();
        view.catalogs
            .get_mut("deepseek")
            .unwrap()
            .insufficient_models = 2;
        let selector = Selector::new(view);
        let notice = selector.catalog_notice().unwrap();
        assert!(notice.contains("2个模型上下文容量不足"));
        assert!(notice.contains("未加入工作列表"));
        assert!(notice.contains("F5"));
    }
    #[test]
    fn field_issues_cycle_without_editing_search_or_model_and_keep_time_visible() {
        use crate::model_catalog::{CatalogField, FieldIssue, FieldIssueKind};
        fn visible_text(buffer: &ratatui::buffer::Buffer) -> String {
            let mut text = String::new();
            for y in 0..buffer.area.height {
                let mut x = 0;
                while x < buffer.area.width {
                    let symbol = buffer[(x, y)].symbol();
                    text.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                text.push('\n');
            }
            text
        }
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::DeepseekSdk;
        view.rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap()
            .field_issues = vec![
            FieldIssue {
                field: CatalogField::Context,
                kind: FieldIssueKind::Invalid,
            },
            FieldIssue {
                field: CatalogField::Output,
                kind: FieldIssueKind::Conflict,
            },
        ];
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".to_owned());
        let cursor = selector.query.cursor_byte;
        assert!(selector.issue_notice().unwrap().contains("1/2"));
        assert!(matches!(
            selector.key(key(KeyCode::PageDown)),
            Action::Continue
        ));
        assert!(selector.issue_notice().unwrap().contains("2/2"));
        assert_eq!(selector.selected_id.as_deref(), Some("deepseek"));
        assert_eq!(selector.query.cursor_byte, cursor);
        assert!(selector.search_focused());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let text = visible_text(terminal.backend().buffer());
        assert!(text.contains("目录更新时间未知"));
        assert!(text.contains("资料问题 2/2"));
        assert!(text.contains("上下文"));
        assert!(text.contains("请求输出"));
        selector.key(key(KeyCode::Down));
        selector.key(key(KeyCode::Up));
        assert!(selector.issue_notice().unwrap().contains("1/2"));
        selector.status = "目录失败；旧资料保留".into();
        let mut tiny = ratatui::Terminal::new(ratatui::backend::TestBackend::new(21, 5)).unwrap();
        tiny.draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        assert!(visible_text(tiny.backend().buffer()).contains("目录失败"));
    }
    #[test]
    fn selected_sdk_and_missing_service_notices_keep_refresh_target_and_time_ownership() {
        let mut view = view();
        let document = view.document.as_mut().unwrap();
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::DeepseekSdk;
        let mut missing = document.models.services["deepseek"].clone();
        missing.display_name = Some("MissingSDK".to_owned());
        document
            .models
            .services
            .insert("missing".to_owned(), missing);
        view.catalogs.insert(
            "missing".to_owned(),
            crate::model_catalog::CatalogView {
                candidates: None,
                insufficient_models: 0,
                error: None,
                loading: false,
                updated_at_unix_seconds: Some(123),
            },
        );
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".to_owned());
        assert!(selector.catalog_notice().is_none());
        assert_eq!(selector.refresh_target().unwrap().0, "deepseek");
        assert!(selector.catalog_lifecycle().unwrap().contains("时间未知"));
        selector.selected_id = Some("strata".to_owned());
        assert!(selector.catalog_notice().unwrap().contains("MissingSDK"));
        assert!(selector.catalog_lifecycle().is_none());
        assert_eq!(selector.refresh_target().unwrap().0, "missing");
    }

    #[test]
    fn directory_acceptance_age_does_not_fake_remote_or_legacy_time() {
        assert!(catalog_age(None, Some(123)).contains("时间未知"));
        assert!(catalog_age(Some(130), Some(123)).contains("时钟变化"));
        assert!(catalog_age(Some(100), Some(125)).contains("25秒"));
        assert!(catalog_age(Some(100), Some(220)).contains("2分钟"));
        assert!(catalog_age(Some(100), Some(7300)).contains("2小时"));
    }

    #[test]
    fn sdk_footer_keeps_details_budget_update_time_and_error_priority() {
        fn visible_text(buffer: &ratatui::buffer::Buffer) -> String {
            let mut text = String::new();
            for y in 0..buffer.area.height {
                let mut x = 0;
                while x < buffer.area.width {
                    let symbol = buffer[(x, y)].symbol();
                    text.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                text.push('\n');
            }
            text
        }
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::DeepseekSdk;
        view.catalogs
            .get_mut("deepseek")
            .unwrap()
            .updated_at_unix_seconds = Some(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                - 120,
        );
        view.rows
            .iter_mut()
            .find(|row| row.id == "deepseek")
            .unwrap()
            .capacity
            .context_source = "官方参考2026-10-13".to_owned();
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".to_owned());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let text = visible_text(terminal.backend().buffer());
        assert!(text.contains("chat_completions"));
        assert!(text.contains("上下文"));
        assert!(text.contains("请求输出"));
        assert!(text.contains("目录更新于2分钟前"));
        assert!(!text.contains("官网核对2026-10-13"));
        assert!(text.contains("F5 刷新资料"));
        selector.status = "刷新失败；旧资料保留".into();
        let mut tiny = ratatui::Terminal::new(ratatui::backend::TestBackend::new(21, 5)).unwrap();
        tiny.draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let text = visible_text(tiny.backend().buffer());
        assert!(text.contains("刷新失败"));
        assert!(!text.contains("目录更新于"));
    }
    #[test]
    fn vertex_uses_the_same_picker_catalog_controls_as_other_sdks() {
        let mut view = view();
        let doc = view.document.as_mut().unwrap();
        doc.models.services.get_mut("deepseek").unwrap().backend = ServiceBackend::GoogleVertex;
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".into());
        assert!(
            matches!(selector.key(key(KeyCode::F(5))), Action::Command(crate::model_management::Command::DiscoverService(id)) if id == "deepseek")
        );
        assert!(
            matches!(selector.key(key(KeyCode::F(6))), Action::Command(crate::model_management::Command::UseAutomaticBudget(id)) if id == "deepseek")
        );
        selector
            .view
            .document
            .as_mut()
            .unwrap()
            .models
            .profiles
            .remove("deepseek");
        selector.selected_id = None;
        assert!(matches!(selector.missing_sdk(), Some((id, _)) if id == "deepseek"));
    }
    #[test]
    fn existing_sdk_selection_refreshes_its_service_and_loading_prevents_duplicate() {
        let mut view = view();
        view.document
            .as_mut()
            .unwrap()
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::DeepseekSdk;
        let mut selector = Selector::new(view);
        selector.selected_id = Some("deepseek".to_owned());
        assert!(
            matches!(selector.key(key(KeyCode::F(5))), Action::Command(crate::model_management::Command::DiscoverService(id)) if id == "deepseek")
        );
        selector.view.catalogs.get_mut("deepseek").unwrap().loading = true;
        assert!(matches!(selector.key(key(KeyCode::F(5))), Action::Continue));
        assert!(selector.catalog_notice().unwrap().contains("正在刷新"));
        selector.selected_id = Some("strata".to_owned());
        assert!(selector.catalog_notice().is_none());
        assert!(matches!(selector.key(key(KeyCode::F(5))), Action::Continue));
    }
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
    fn existing_service_models_still_expose_catalog_failure_without_unavailable_retry() {
        let mut view = view();
        let row = view
            .rows
            .iter()
            .find(|row| row.service_id == "deepseek")
            .unwrap();
        let id = row.id.clone();
        view.catalogs.get_mut("deepseek").unwrap().error =
            Some("模型目录获取失败：HTTP 401；已有资料保留".into());
        let mut selector = Selector::new(view);
        selector.selected_id = Some(id);
        let notice = selector.catalog_notice().unwrap();
        assert!(notice.contains("HTTP 401") && notice.contains("已有资料保留"));
        assert!(!notice.contains("F5"));
        assert!(matches!(selector.key(key(KeyCode::F(5))), Action::Continue));
    }
    #[test]
    fn model_picker_ignores_configuration_shortcut_and_renders_clean_details() {
        let mut view = view();
        view.rows.truncate(1);
        view.rows[0].service_label = "自定义厂商".to_owned();
        view.rows[0].label = "模型名字".to_owned();
        let mut selector = Selector::new(view);
        assert!(matches!(selector.key(key(KeyCode::F(2))), Action::Continue));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            text.push('\n');
        }
        assert!(text.contains("模型名字 · 自定义厂商 · chat_completions"));
        assert!(text.contains("上下文"));
        assert!(text.contains("请求输出"));
        assert!(text.contains("输出上限"));
        assert!(text.contains("未确认"));
        assert!(!text.contains("F2"));
    }
    #[test]
    fn capacity_notice_distinguishes_sources_and_never_overrides_errors() {
        fn line(buffer: &ratatui::buffer::Buffer, y: u16) -> String {
            let mut result = String::new();
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                result.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            result.trim_end().to_owned()
        }
        let mut view = view();
        view.rows.truncate(1);
        let id = view.rows[0].id.clone();
        let profile = view
            .document
            .as_mut()
            .unwrap()
            .models
            .profiles
            .get_mut(&id)
            .unwrap();
        profile.context_window_tokens = 262144;
        profile.max_output_tokens = 4096;
        view.rows[0].capacity = crate::model_budget::CapacityFacts {
            context: Some(1048576),
            output: Some(131072),
            context_origin: crate::model_budget::CapacityOrigin::Catalog,
            output_origin: crate::model_budget::CapacityOrigin::Official,
            context_source: "目录/context_window".to_owned(),
            output_source: "官方参考（核对2026-10-13）：https://example.test".to_owned(),
        };
        let mut selector = Selector::new(view);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let all = |terminal: &ratatui::Terminal<ratatui::backend::TestBackend>| {
            (0..20)
                .map(|y| line(terminal.backend().buffer(), y))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let rendered = all(&terminal);
        assert!(rendered.contains("262K · 手动"));
        assert!(rendered.contains("4K"));
        assert!(rendered.contains("1.05M · 目录"));
        assert!(rendered.contains("131K · 官网参考"));
        let mut narrow =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(40, 20)).unwrap();
        narrow
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let rendered = all(&narrow);
        assert!(rendered.contains("262K · 手动"));
        assert!(rendered.contains("请求输出"));
        selector.status = "操作失败；原配置保留".into();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        assert!(all(&terminal).contains("操作失败；原配置保留"));
        selector.status.clear();
        let service = selector.view.rows[0].service_id.clone();
        selector.view.catalogs.get_mut(&service).unwrap().error =
            Some("目录失败；已有资料保留".into());
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        assert!(all(&terminal).contains("目录失败；已有资料保留"));
    }

    #[test]
    fn model_details_ellipsize_by_display_columns_and_use_explicit_protocol() {
        let mut view = view();
        view.rows.truncate(1);
        let id = view.rows[0].id.clone();
        view.rows[0].service_label = "厂商名称中文".to_owned();
        view.rows[0].label = "模型名称很长很长".to_owned();
        view.document
            .as_mut()
            .unwrap()
            .models
            .profiles
            .get_mut(&id)
            .unwrap()
            .protocol = "responses".to_owned();
        let detail = model_detail(&view, &view.rows[0]);
        assert_eq!(detail, "模型名称很长很长 · 厂商名称中文 · responses");
        for width in [0, 1, 2, 8, 21, 80] {
            let clipped = super::super::truncate_columns(&detail, width);
            assert!(clipped.width() <= usize::from(width));
            if width > 0 && detail.width() > usize::from(width) {
                assert!(clipped.ends_with('…'));
            }
        }
        let mut selector = Selector::new(view);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(21, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let footer = selector.model_footer(&LocaleSnapshot::new("zh-Hans").unwrap(), 21, 15);
        assert!(
            footer
                .iter()
                .any(|line| line.to_string() == super::super::truncate_columns(&detail, 21))
        );
        assert!(footer.iter().all(|line| line.width() <= 21));
    }
    #[test]
    fn retired_f4_does_not_close_model_selector() {
        let mut selector = Selector::new(view());
        assert!(!matches!(selector.key(key(KeyCode::F(4))), Action::Close));
        assert!(matches!(selector.key(key(KeyCode::Esc)), Action::Close));
    }

    #[test]
    fn sdk_without_profiles_offers_explicit_retry_and_reports_failure() {
        let mut view = view();
        let document = view.document.as_mut().unwrap();
        document.models.profiles.clear();
        let id = document.models.services.keys().next().unwrap().clone();
        document.models.services.get_mut(&id).unwrap().backend =
            crate::app_config::ServiceBackend::DeepseekSdk;
        view.rows.clear();
        let mut selector = Selector::new(view.clone());
        assert!(
            matches!(selector.key(key(KeyCode::F(5))),Action::Command(crate::model_management::Command::DiscoverService(service)) if service==id)
        );
        assert!(selector.catalog_notice().unwrap().contains("F5"));
        selector.receive(
            view,
            &Err(crate::model_management::ManagementError::Failure {
                kind: crate::model_management::ManagementErrorKind::InvalidConfiguration,
                message: "目录获取失败".into(),
            }),
        );
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(text.contains("F5"));
        assert!(
            LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&selector.status)
                .contains("目录获取失败")
        );
    }
    #[test]
    fn search_matches_model_and_connection_names_without_protocol_details() {
        let mut view = view();
        let template = view.rows[0].clone();
        view.rows = ["deepseek-flash", "deepseek-v4-pro", "hidden-flash"]
            .into_iter()
            .map(|name| {
                let mut row = template.clone();
                row.id = name.to_owned();
                row.label = name.to_owned();
                row.service_label = "deepseek sdk".to_owned();
                row.visible = name != "hidden-flash";
                row
            })
            .collect();
        let mut selector = Selector::new(view);
        selector.key(key(KeyCode::Char('a')));
        assert_eq!(
            selector
                .filtered()
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            ["deepseek-flash"]
        );
        selector.key(key(KeyCode::Esc));
        selector.paste("chat_completions");
        assert!(selector.filtered().is_empty());
        selector.key(key(KeyCode::Esc));
        selector.paste("SDK");
        assert_eq!(selector.filtered().len(), 2);
        selector.key(key(KeyCode::Esc));
        assert_eq!(selector.filtered().len(), 2);
        assert!(selector.filtered().iter().all(|row| row.visible));
    }
    #[test]
    fn search_draw_exposes_native_cursor_and_edits_immediately() {
        use ratatui::backend::Backend;
        let mut selector = Selector::new(view());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        assert_eq!(
            terminal.backend_mut().get_cursor_position().unwrap(),
            (6, 0).into()
        );
        for ch in "strata".chars() {
            selector.key(key(KeyCode::Char(ch)));
        }
        assert_eq!(selector.filtered().len(), 2);
        selector.key(key(KeyCode::Home));
        selector.key(key(KeyCode::Delete));
        assert_eq!(selector.query.text, "trata");
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn many_models() -> View {
        let mut view = view();
        let template = view.rows[0].clone();
        view.rows = (0..30)
            .map(|index| {
                let mut row = template.clone();
                row.id = format!("model-{index:02}");
                row.label = format!("Model {index:02}");
                row.service_label = if index < 15 { "First" } else { "Second" }.to_owned();
                row.service_id = row.service_label.clone();
                row.reasoning_available = false;
                row.current = false;
                row
            })
            .collect();
        view
    }

    #[test]
    fn mouse_uses_rendered_scrolled_rows_and_hover_never_applies() {
        let mut selector = Selector::new(many_models());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
        let render = |terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>,
                      selector: &mut Selector| {
            terminal
                .draw(|frame| selector.draw(frame, Rect::new(3, 1, 70, 10)))
                .unwrap();
        };
        render(&mut terminal, &mut selector);
        let first = selector.selected_id.clone();
        let x = selector.list_area.x;
        let y = selector.list_area.y;
        assert!(matches!(
            selector.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y)),
            Action::Continue
        ));
        assert_eq!(selector.selected_id, first); // group title is not selectable
        assert!(matches!(
            selector.mouse(mouse(MouseEventKind::Moved, x, y + 2)),
            Action::Continue
        ));
        assert_eq!(selector.selected_id, first);
        render(&mut terminal, &mut selector);
        assert_eq!(terminal.backend().buffer()[(x, y + 2)].bg, theme::SELECTED);
        selector.mouse(mouse(MouseEventKind::Moved, 0, 0));
        render(&mut terminal, &mut selector);
        assert_ne!(terminal.backend().buffer()[(x, y + 2)].bg, theme::SELECTED);
        selector.mouse(mouse(MouseEventKind::ScrollDown, x, y));
        render(&mut terminal, &mut selector);
        assert_eq!(
            selector.list.offset(),
            1,
            "first wheel moves viewport immediately"
        );
        for _ in 0..19 {
            selector.mouse(mouse(MouseEventKind::ScrollDown, x, y));
            render(&mut terminal, &mut selector);
        }
        assert_eq!(selector.list.offset(), 20);
        assert!(selector.list.offset() > 0);
        let index = selector
            .visible_rows
            .iter()
            .position(Option::is_some)
            .unwrap();
        let Some(RowTarget::Model(expected)) = selector.visible_rows[index].clone() else {
            panic!()
        };
        let Action::Use(choice) = selector.mouse(mouse(
            MouseEventKind::Down(MouseButton::Left),
            x,
            y + index as u16,
        )) else {
            panic!("click follows Enter")
        };
        assert_eq!(choice.profile, expected);
        selector.paste("Model 29");
        render(&mut terminal, &mut selector);
        assert_eq!(selector.filtered().len(), 1);
        assert!(
            matches!(selector.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y + 1)), Action::Use(choice) if choice.profile == "model-29")
        );
        let before = selector.selected_id.clone();
        selector.mouse(mouse(MouseEventKind::ScrollUp, 0, 0));
        assert_eq!(selector.selected_id, before); // background remains isolated
    }

    #[test]
    fn single_line_viewport_scrolls_past_service_heading_and_arrows_still_move_candidates() {
        let mut selector = Selector::new(many_models());
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(50, 5)).unwrap();
        for _ in 0..20 {
            terminal
                .draw(|frame| selector.draw(frame, Rect::new(2, 1, 45, 3)))
                .unwrap();
            let old_offset = selector.list.offset();
            selector.mouse(mouse(
                MouseEventKind::ScrollDown,
                selector.list_area.x,
                selector.list_area.y,
            ));
            terminal
                .draw(|frame| selector.draw(frame, Rect::new(2, 1, 45, 3)))
                .unwrap();
            assert!(selector.list.offset() > old_offset);
            assert!(matches!(
                selector.visible_rows.first(),
                Some(Some(RowTarget::Model(_)))
            ));
        }
        let before = selector.selected_id.clone().unwrap();
        selector.key(key(KeyCode::Up));
        assert!(selector.selected_id.as_ref().unwrap() < &before);
    }

    #[test]
    fn long_unicode_search_keeps_cursor_visible_and_paste_is_single_line() {
        use ratatui::backend::Backend;
        let mut selector = Selector::new(view());
        selector.paste("中文中文中文中文\r\n模型");
        assert!(!selector.query.text.contains('\n'));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(18, 10)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, Rect::new(2, 1, 14, 8)))
            .unwrap();
        let cursor = terminal.backend_mut().get_cursor_position().unwrap();
        assert_eq!(cursor, (14, 1).into());
        assert_eq!(terminal.backend().buffer()[(12, 1)].symbol(), "型");
        selector.key(key(KeyCode::Home));
        terminal
            .draw(|frame| selector.draw(frame, Rect::new(2, 1, 14, 8)))
            .unwrap();
        assert_eq!(
            terminal.backend_mut().get_cursor_position().unwrap(),
            (8, 1).into()
        );
        assert_eq!(terminal.backend().buffer()[(8, 1)].symbol(), "中");
    }

    #[test]
    fn mouse_model_then_thinking_matches_keyboard_application_and_unavailable_stays_open() {
        let mut view = many_models();
        view.rows.truncate(2);
        view.rows[0].reasoning_available = true;
        view.rows[1].unavailable = Some("credential missing".into());
        let mut selector = Selector::new(view);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let x = selector.list_area.x;
        let y = selector.list_area.y;
        assert!(matches!(
            selector.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y + 2)),
            Action::Continue
        ));
        assert!(matches!(selector.page, Page::Models));
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        assert!(matches!(
            selector.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y + 1)),
            Action::Continue
        ));
        assert!(matches!(selector.page, Page::Thinking { .. }));
        terminal
            .draw(|frame| selector.draw(frame, frame.area()))
            .unwrap();
        let y = selector.list_area.y;
        assert!(matches!(
            selector.mouse(mouse(MouseEventKind::Moved, x, y + 1)),
            Action::Continue
        ));
        let Action::Use(choice) =
            selector.mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y + 1))
        else {
            panic!()
        };
        assert_eq!(choice.profile, "model-00");
        assert_eq!(choice.reasoning, ReasoningPolicy::ServiceDefault);
    }

    #[test]
    fn same_named_connections_render_separate_stable_service_groups() {
        let mut view = view();
        let document = view.document.as_mut().unwrap();
        for service in document.models.services.values_mut() {
            service.display_name = Some("same-connection".to_owned());
        }
        let labels = document.models.service_labels();
        for row in &mut view.rows {
            row.service_label = labels[row.service_id.as_str()].clone();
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
        assert!(text.contains("same-connection · api.deepseek.com"));
        assert!(text.contains("same-connection · 127.0.0.1:8081"));
        assert!(!text.contains("[deepseek]") && !text.contains("[strata]"));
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
    fn selection_feedback_renders_reasons_and_actual_recovery_outcome() {
        use crate::model_runtime::{ModelSelectionError, SessionPreparationError};
        use clew::ModelErrorReason;
        fn visible_text(buffer: &ratatui::buffer::Buffer) -> String {
            let mut text = String::new();
            for y in 0..buffer.area.height {
                let mut x = 0;
                while x < buffer.area.width {
                    let symbol = buffer[(x, y)].symbol();
                    text.extend(symbol.chars().filter(|ch| !ch.is_whitespace()));
                    x += symbol.width().max(1) as u16;
                }
            }
            text
        }
        for (reason, expected) in [(ModelErrorReason::HistoryProjectionInvalid, "历史完整性")]
        {
            for restored in [true, false] {
                let mut selector = Selector::new(view());
                selector.selected_id = Some("strata".to_owned());
                let initial = selector
                    .view
                    .rows
                    .iter()
                    .find(|row| row.id == "strata")
                    .unwrap()
                    .working_reasoning
                    .clone();
                assert!(matches!(
                    selector.key(key(KeyCode::Enter)),
                    Action::Continue
                ));
                let Page::Thinking {
                    options, selected, ..
                } = &selector.page
                else {
                    panic!("unknown thinking is an explicit choice stage")
                };
                assert_eq!(options[*selected], initial);
                let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
                    panic!("accept the current policy before testing recovery feedback")
                };
                assert_eq!(choice.reasoning, initial);
                let candidate = SessionPreparationError::History(Some(reason));
                let error = if restored {
                    ModelSelectionError::Restored(candidate)
                } else {
                    ModelSelectionError::RestoreFailed {
                        candidate,
                        fallback: SessionPreparationError::Other("fixture reopen failure".into()),
                        path: "fixture-thread.jsonl".into(),
                    }
                };
                selector.failed(choice, error);
                let mut terminal =
                    ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
                terminal
                    .draw(|frame| selector.draw(frame, frame.area()))
                    .unwrap();
                let text = visible_text(terminal.backend().buffer());
                assert!(text.contains(expected));
                assert!(!text.contains("原工作模型保持"));
                if restored {
                    assert!(text.contains("已用原配置恢复原模型"));
                    assert!(!text.contains("当前无法继续提问"));
                } else {
                    assert!(text.contains("原配置恢复也失败"));
                    assert!(text.contains("当前无法继续提问"));
                    assert!(!text.contains("已用原配置恢复原模型"));
                }
                assert!(matches!(selector.key(key(KeyCode::Esc)), Action::Continue));
                assert!(matches!(selector.page, Page::Models));
            }
        }
    }

    #[test]
    fn search_keeps_user_connection_group_and_incompatible_choice_has_explicit_new_thread_route() {
        let mut selector = Selector::new(view());
        for ch in "strata".chars() {
            selector.key(key(KeyCode::Char(ch)));
        }
        assert_eq!(selector.filtered().len(), 2);
        assert!(
            selector
                .filtered()
                .iter()
                .all(|row| row.service_id == "strata")
        );
        selector.selected_id = Some("strata".into());
        let initial = selector
            .view
            .rows
            .iter()
            .find(|row| row.id == "strata")
            .unwrap()
            .working_reasoning
            .clone();
        assert!(matches!(
            selector.key(key(KeyCode::Enter)),
            Action::Continue
        ));
        let Page::Thinking {
            options, selected, ..
        } = &selector.page
        else {
            panic!("unknown thinking remains selectable")
        };
        assert_eq!(options[*selected], initial);
        let Action::Use(choice) = selector.key(key(KeyCode::Enter)) else {
            panic!("explicitly use the existing reasoning policy")
        };
        assert_eq!(choice.profile, "strata");
        assert_eq!(choice.reasoning, initial);
        selector.failed(
            choice,
            crate::model_runtime::ModelSelectionError::Rejected(
                crate::model_runtime::SessionPreparationError::Other("incompatible history".into()),
            ),
        );
        let Action::Use(choice) = selector.key(key(KeyCode::Char('n'))) else {
            panic!()
        };
        assert!(choice.new_thread);
    }
}
