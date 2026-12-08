//! Account page owns selection and hit regions, never credentials or OAuth.
use super::theme;
use crate::siwc_management::{AccountCommand, AccountView, status_messages};
use codebase_agent::i18n::{LocaleSnapshot, Text, messages};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::Rect,
    style::Style,
    text::Line,
    widgets::{List, ListItem, ListState, Paragraph},
};

pub(super) struct Configuration {
    view: AccountView,
    registration: Option<String>,
    selected: usize,
    list: ListState,
    regions: Vec<(usize, Rect)>,
}

impl Configuration {
    pub fn new(view: AccountView, registration: Option<String>) -> Self {
        Self {
            view,
            registration,
            selected: 0,
            list: ListState::default(),
            regions: Vec::new(),
        }
    }
    pub fn refresh(&mut self, view: AccountView) {
        self.view = view;
    }
    pub fn set_registration(&mut self, registration: Option<String>) {
        self.registration = registration;
    }
    pub fn accept_if_unselected(&mut self, registration: String) {
        if self.registration.is_none() {
            self.registration = Some(registration);
        }
    }
    #[cfg(test)]
    fn options(&self) -> Vec<(String, AccountCommand)> {
        self.options_text()
            .into_iter()
            .map(|(text, action)| (LocaleSnapshot::new("zh-Hans").unwrap().text(&text), action))
            .collect()
    }
    fn options_text(&self) -> Vec<(Text, AccountCommand)> {
        if self.view.running {
            return vec![
                (messages::account_cancel().into(), AccountCommand::Cancel),
                (
                    messages::account_browser().into(),
                    AccountCommand::OpenLoginUrl,
                ),
            ];
        }
        let mut options = Vec::new();
        for connection in &self.view.connections {
            let (identity, plan) = status_messages(&connection.status);
            options.push((
                messages::account_select(
                    connection
                        .email
                        .clone()
                        .map(Text::from)
                        .unwrap_or_else(|| messages::account_verified().into()),
                    connection
                        .registration_id
                        .chars()
                        .take(8)
                        .collect::<String>(),
                    identity,
                    plan,
                )
                .into(),
                AccountCommand::Select(connection.registration_id.clone()),
            ));
        }
        options.push((
            "Continue with ChatGPT".into(),
            AccountCommand::Login(self.registration.clone()),
        ));
        if let Some(registration) = &self.registration {
            options.push((messages::account_add().into(), AccountCommand::Login(None)));
            options.push((
                messages::account_reauth().into(),
                AccountCommand::Login(Some(registration.clone())),
            ));
            options.push((
                messages::account_disconnect().into(),
                AccountCommand::Disconnect(registration.clone()),
            ));
        }
        options.push((
            messages::account_manage_usage().into(),
            AccountCommand::ManageUsage,
        ));
        options.push((messages::account_refresh().into(), AccountCommand::Refresh));
        if self.view.usage_notice {
            options.push((
                messages::account_acknowledge().into(),
                AccountCommand::AcknowledgeUsage,
            ));
        }
        options
    }
    pub fn key(&mut self, key: KeyEvent) -> Option<AccountCommand> {
        match key.code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => {
                self.selected = (self.selected + 1).min(self.options_text().len().saturating_sub(1))
            }
            KeyCode::Enter => {
                return self
                    .options_text()
                    .get(self.selected)
                    .map(|(_, command)| command.clone());
            }
            KeyCode::Char('o') if self.view.running => return Some(AccountCommand::OpenLoginUrl),
            KeyCode::Char('u') => return Some(AccountCommand::ManageUsage),
            KeyCode::Char('r') => return Some(AccountCommand::Refresh),
            KeyCode::Char('c') if self.view.running => return Some(AccountCommand::Cancel),
            _ => {}
        }
        None
    }
    pub fn mouse(&mut self, mouse: MouseEvent) -> Option<AccountCommand> {
        if let Some((index, _)) = self
            .regions
            .iter()
            .find(|(_, area)| area.contains((mouse.column, mouse.row).into()))
        {
            self.selected = *index;
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                return self
                    .options_text()
                    .get(*index)
                    .map(|(_, command)| command.clone());
            }
        }
        if mouse.kind == MouseEventKind::ScrollDown {
            self.selected = (self.selected + 1).min(self.options_text().len().saturating_sub(1));
        }
        if mouse.kind == MouseEventKind::ScrollUp {
            self.selected = self.selected.saturating_sub(1);
        }
        None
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
        let mut header = Vec::new();
        header.push(Line::from(locale.format(&messages::account_separate())));
        if let Some(registration) = &self.registration {
            let connection = self
                .view
                .connections
                .iter()
                .find(|connection| &connection.registration_id == registration);
            if let Some(connection) = connection {
                let (identity, plan) = status_messages(&connection.status);
                header.push(Line::from(
                    locale.format(&messages::account_connection(
                        connection
                            .email
                            .clone()
                            .map(Text::from)
                            .unwrap_or_else(|| messages::account_verified().into()),
                        registration.chars().take(8).collect::<String>(),
                    )),
                ));
                header.push(Line::from(
                    locale.format(&messages::account_status(identity, plan)),
                ));
            } else {
                header.push(Line::from(locale.format(&messages::account_incomplete())));
            }
        } else {
            header.push(Line::from(locale.format(&messages::account_choose())));
        }
        if self.view.loading {
            header.push(Line::from(locale.format(&messages::account_loading())));
        }
        if self.view.usage_notice {
            header.push(Line::from(locale.format(&messages::account_plan_notice())));
        }
        if !self.view.message.is_empty() {
            header.extend(
                super::wrap_conversation(&locale.text(&self.view.message), area.width)
                    .into_iter()
                    .map(Line::from),
            );
        }
        if !self.view.browser_opened
            && let Some(url) = &self.view.authorization_url
        {
            header.extend(
                super::wrap_conversation(url, area.width)
                    .into_iter()
                    .map(Line::from),
            );
        }
        let header_height = (header.len() as u16).min(area.height.saturating_sub(3));
        frame.render_widget(
            Paragraph::new(header).style(Style::default().fg(theme::MUTED)),
            Rect::new(area.x, area.y, area.width, header_height),
        );
        let list_area = Rect::new(
            area.x,
            area.y + header_height,
            area.width,
            area.height.saturating_sub(header_height),
        );
        let options = self.options_text();
        self.selected = self.selected.min(options.len().saturating_sub(1));
        self.list.select(Some(self.selected));
        frame.render_stateful_widget(
            List::new(
                options
                    .iter()
                    .map(|(label, _)| ListItem::new(locale.text(label)))
                    .collect::<Vec<_>>(),
            )
            .highlight_symbol("› ")
            .highlight_style(Style::default().fg(theme::TEXT)),
            list_area,
            &mut self.list,
        );
        self.regions = options
            .iter()
            .enumerate()
            .skip(self.list.offset())
            .take(list_area.height as usize)
            .enumerate()
            .map(|(row, (index, _))| {
                (
                    index,
                    Rect::new(list_area.x, list_area.y + row as u16, list_area.width, 1),
                )
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_registration_is_not_presented_as_a_verified_account() {
        let mut page =
            Configuration::new(AccountView::default(), Some("qWBe9fy-attempt".to_owned()));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        terminal
            .draw(|frame| page.draw(frame, frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..buffer.area.height {
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                rendered.push_str(symbol);
                x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            rendered.push('\n');
        }
        assert!(!rendered.contains("qWBe9fy"));
        assert!(rendered.contains("尚未完成身份验证"));
        assert!(
            page.options()
                .iter()
                .all(|(_, command)| !matches!(command, AccountCommand::Select(_)))
        );
        assert!(page.options().iter().any(|(_, command)| matches!(command, AccountCommand::Login(Some(id)) if id == "qWBe9fy-attempt")));
    }
    #[test]
    fn verified_account_without_email_has_an_explicit_identity_and_connection_number() {
        let page = Configuration::new(
            AccountView {
                connections: vec![codebase_agent::siwc_auth::SavedConnection {
                    registration_id: "verified-registration".to_owned(),
                    email: None,
                    client_id: Some("issued-client".to_owned()),
                    status: codebase_agent::siwc_auth::ConnectionStatus::SignedOut,
                    generation: 2,
                    usage_notice_pending: false,
                }],
                ..Default::default()
            },
            Some("verified-registration".to_owned()),
        );
        let options = page.options();
        let label = options
            .iter()
            .find_map(|(label, command)| {
                matches!(command, AccountCommand::Select(_)).then_some(label)
            })
            .unwrap();
        assert!(label.contains("连接编号 verifie"));
        assert!(label.contains("已验证账号（未提供邮箱）"));
    }
    #[test]
    fn new_account_starts_login_and_waiting_can_cancel_without_exposing_key_fields() {
        let mut page = Configuration::new(AccountView::default(), None);
        assert!(matches!(
            page.key(KeyEvent::new(
                KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE
            )),
            Some(AccountCommand::Login(None))
        ));
        page.refresh(AccountView {
            running: true,
            ..Default::default()
        });
        assert!(matches!(
            page.key(KeyEvent::new(
                KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE
            )),
            Some(AccountCommand::Cancel)
        ));
    }
    #[test]
    fn existing_registration_reauth_disconnect_and_usage_are_explicit() {
        let page = Configuration::new(AccountView::default(), Some("registration-a".to_owned()));
        let options = page.options();
        assert!(options.iter().any(|(_,command)| matches!(command, AccountCommand::Login(Some(id)) if id == "registration-a")));
        assert!(options.iter().any(|(_,command)| matches!(command, AccountCommand::Disconnect(id) if id == "registration-a")));
        assert!(
            options
                .iter()
                .any(|(_, command)| matches!(command, AccountCommand::Login(None)))
        );
        assert!(
            options
                .iter()
                .any(|(_, command)| matches!(command, AccountCommand::ManageUsage))
        );
    }
}
