//! Read-only projection of the user's saved configuration and this session.
//! Opening and scrolling the panel never discovers or probes endpoints.
use super::{modal, theme, wrap_conversation};
use crate::mcp_management::Snapshot;
use clew::i18n::{LocaleSnapshot, messages};
use clew::mcp::McpRuntimeStatus;
use crossterm::event::{KeyCode, MouseEventKind};
use ratatui::{Frame, layout::Rect, style::Style, widgets::Paragraph};

fn diagnosis(locale: &LocaleSnapshot, code: &str) -> String {
    let hint = match code {
        "McpAuthRequired" => messages::mcp_panel_hint_auth(),
        "McpAuthUnavailable" => messages::mcp_panel_hint_vault(),
        "McpInsufficientScope" | "McpAccessDenied" => messages::mcp_panel_hint_scope(),
        // Legacy directory records remain readable without suggesting that
        // current clients still apply the retired public-address filter.
        "McpUnavailable" | "McpTimeout" | "McpNetworkDns" | "McpNetworkPublicDns" => {
            messages::mcp_panel_hint_network()
        }
        "McpNetworkProxy" => messages::mcp_panel_hint_proxy(),
        "McpLaunchDenied" | "McpRunnerUnavailable" | "McpEnvironmentUnavailable" => {
            messages::mcp_panel_hint_launch()
        }
        "McpCleanupUnconfirmed" => messages::mcp_panel_hint_cleanup(),
        "McpInvalidConfig" => messages::mcp_panel_hint_config(),
        "McpInvalidSchema"
        | "McpNoMatchingTools"
        | "McpCatalogUnavailable"
        | "McpCatalogBudget" => messages::mcp_panel_hint_catalog(),
        "McpProtocolError" | "McpRemoteError" | "McpResponseTooLarge" => {
            messages::mcp_panel_hint_protocol()
        }
        _ => return code.to_owned(),
    };
    format!("{} ({code})", locale.format(&hint))
}

pub(super) struct Panel {
    saved: Option<Snapshot>,
    published: Option<Vec<String>>,
    runtime: Option<McpRuntimeStatus>,
    scroll: usize,
    visible_rows: usize,
    scroll_max: usize,
}

impl Panel {
    pub(super) fn new(
        saved: Option<Snapshot>,
        published: Option<Vec<String>>,
        runtime: Option<McpRuntimeStatus>,
    ) -> Self {
        Self {
            saved,
            published,
            runtime,
            scroll: 0,
            visible_rows: 1,
            scroll_max: 0,
        }
    }

    fn scroll(&mut self, direction: isize) {
        self.scroll = self
            .scroll
            .saturating_add_signed(direction)
            .min(self.scroll_max);
    }

    /// Returns true only on the panel's explicit close key.
    pub(super) fn handle_key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Esc => return true,
            KeyCode::Up => self.scroll(-1),
            KeyCode::Down => self.scroll(1),
            KeyCode::PageUp => self.scroll(-(self.visible_rows as isize)),
            KeyCode::PageDown => self.scroll(self.visible_rows as isize),
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll = self.scroll_max,
            _ => {}
        }
        false
    }

    pub(super) fn handle_mouse(&mut self, event: MouseEventKind) {
        match event {
            MouseEventKind::ScrollUp => self.scroll(-3),
            MouseEventKind::ScrollDown => self.scroll(3),
            _ => {}
        }
    }

    fn content(&self, locale: &LocaleSnapshot) -> String {
        let mut lines = vec![locale.format(&messages::mcp_panel_current())];
        match &self.published {
            None => lines.push(locale.format(&messages::mcp_panel_no_session())),
            Some(tools) if tools.is_empty() => {
                lines.push(locale.format(&messages::mcp_panel_no_tools()));
            }
            Some(tools) => {
                lines.extend(tools.iter().map(|alias| format!("  {alias}")));
                lines.push(locale.format(&messages::mcp_panel_approval()));
            }
        }
        lines.push(String::new());
        lines.push(locale.format(&messages::mcp_panel_saved()));
        match &self.saved {
            None => lines.push(locale.format(&messages::mcp_panel_config_unavailable())),
            Some(saved) if saved.servers.is_empty() => {
                lines.push(locale.format(&messages::mcp_panel_config_empty()));
            }
            Some(saved) => {
                for entry in &saved.servers {
                    let enabled = if entry.enabled {
                        messages::mcp_panel_enabled()
                    } else {
                        messages::mcp_panel_disabled()
                    };
                    lines.push(format!(
                        "  {} · {} · {}",
                        entry.id,
                        entry.transport,
                        locale.format(&enabled)
                    ));
                    if entry.allow_resources {
                        lines.push(format!(
                            "    {}",
                            locale.format(&messages::mcp_panel_resources_allowed())
                        ));
                    }
                    if let Some(denied) = &entry.denied_tools {
                        lines.push(format!(
                            "    {}",
                            locale.format(&messages::mcp_panel_discovered(denied.len() as u64))
                        ));
                    } else if !entry.enabled_tools.is_empty() {
                        lines.push(format!(
                            "    {}: {}",
                            locale.format(&messages::mcp_panel_allowlist()),
                            entry.enabled_tools.join(", ")
                        ));
                    }
                }
            }
        }
        lines.push(String::new());
        if let Some(runtime) = &self.runtime {
            let message = match runtime {
                McpRuntimeStatus::Inactive => messages::mcp_panel_state_inactive(),
                McpRuntimeStatus::Pending => messages::mcp_panel_state_pending(),
                McpRuntimeStatus::Refreshing => messages::mcp_panel_state_refreshing(),
                McpRuntimeStatus::Partial { .. } => messages::mcp_panel_state_partial(),
                McpRuntimeStatus::Ready => messages::mcp_panel_state_ready(),
                McpRuntimeStatus::Failed { .. } => messages::mcp_panel_state_failed(),
            };
            lines.push(locale.format(&message));
            match runtime {
                McpRuntimeStatus::Partial { server_errors } => lines.extend(
                    server_errors
                        .iter()
                        .map(|(id, code)| format!("    {id} · {}", diagnosis(locale, code))),
                ),
                McpRuntimeStatus::Failed { code } => lines.push(diagnosis(locale, code)),
                _ => {}
            }
        }
        lines.push(locale.format(&messages::mcp_panel_no_probe()));
        lines.join("\n")
    }

    pub(super) fn draw(&mut self, frame: &mut Frame<'_>, locale: &LocaleSnapshot) {
        let area = modal::area(frame.area(), 85, 24);
        modal::dim(frame);
        let inner = modal::panel(frame, area, &locale.format(&messages::mcp_panel_title()));
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let help_height = u16::from(inner.height >= 4);
        let viewport = Rect::new(inner.x, inner.y, inner.width, inner.height - help_height);
        let text = self.content(locale);
        let lines = wrap_conversation(&text, inner.width);
        self.visible_rows = usize::from(viewport.height);
        self.scroll_max = lines.len().saturating_sub(self.visible_rows);
        self.scroll = self.scroll.min(self.scroll_max);
        let visible = lines
            .into_iter()
            .skip(self.scroll)
            .take(self.visible_rows)
            .collect::<Vec<_>>();
        frame.render_widget(
            Paragraph::new(visible.join("\n")).style(Style::default().fg(theme::TEXT)),
            viewport,
        );
        if help_height > 0 {
            frame.render_widget(
                Paragraph::new(locale.format(&messages::mcp_panel_help()))
                    .style(Style::default().fg(theme::MUTED)),
                Rect::new(inner.x, viewport.bottom(), inner.width, help_height),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp_management::ServerSummary;

    #[test]
    fn runtime_failures_show_recovery_without_losing_service_or_code() {
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let mut panel = Panel::new(
                None,
                None,
                Some(McpRuntimeStatus::Partial {
                    server_errors: [
                        ("notes".into(), "McpNetworkProxy"),
                        ("docs".into(), "McpAuthRequired"),
                    ]
                    .into(),
                }),
            );
            let text = panel.content(&locale);
            assert!(text.contains(&format!(
                "notes · {} (McpNetworkProxy)",
                locale.format(&messages::mcp_panel_hint_proxy())
            )));
            assert!(text.contains(&format!(
                "docs · {} (McpAuthRequired)",
                locale.format(&messages::mcp_panel_hint_auth())
            )));
            panel.runtime = Some(McpRuntimeStatus::Failed {
                code: "McpAuthUnavailable",
            });
            let text = panel.content(&locale);
            assert!(text.contains(&locale.format(&messages::mcp_panel_hint_vault())));
            assert!(text.contains("McpAuthUnavailable"));
            assert!(!text.contains("McpNetworkProxy"));
        }
    }

    #[test]
    fn saved_enabled_is_not_an_active_tool_or_connection_claim() {
        let saved = Snapshot {
            version: "fixture-version".into(),
            servers: vec![ServerSummary {
                configuration_error: None,
                trust_read_only_hints: false,
                owner: clew::mcp::McpOwner::Manual,
                id: "fixture".into(),
                transport: "streamable_http",
                enabled: true,
                enabled_tools: vec!["lookup".into()],
                denied_tools: None,
                http_origin: Some("https://private-origin.invalid".into()),
                authorization: None,
                allow_resources: true,
            }],
        };
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let panel = Panel::new(None, None, None);
            let text = panel.content(&locale);
            assert!(text.contains(&locale.format(&messages::mcp_panel_no_session())));
            assert!(text.contains(&locale.format(&messages::mcp_panel_config_unavailable())));
        }
        let locale = LocaleSnapshot::new("en").unwrap();
        let mut panel = Panel::new(Some(saved), Some(vec![]), Some(McpRuntimeStatus::Pending));
        let text = panel.content(&locale);
        assert!(text.contains("fixture · streamable_http"));
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let language = LocaleSnapshot::new(language).unwrap();
            assert!(
                panel
                    .content(&language)
                    .contains(&language.format(&messages::mcp_panel_resources_allowed()))
            );
        }
        assert!(!text.contains("list_mcp_resources") && !text.contains("read_mcp_resource"));
        assert!(text.contains(&locale.format(&messages::mcp_panel_no_tools())));
        assert!(text.contains(&locale.format(&messages::mcp_panel_state_pending())));
        assert!(!text.contains("mcp__fixture__lookup"));
        assert!(!text.contains("private-origin") && !text.contains("fixture-version"));
        panel.published = Some(vec![
            "mcp__fixture__lookup".into(),
            "list_mcp_resources".into(),
            "read_mcp_resource".into(),
        ]);
        panel.runtime = Some(McpRuntimeStatus::Ready);
        let text = panel.content(&locale);
        assert!(text.contains("mcp__fixture__lookup"));
        assert!(text.contains("list_mcp_resources") && text.contains("read_mcp_resource"));
        assert!(text.contains(&locale.format(&messages::mcp_panel_approval())));
        assert!(text.contains(&locale.format(&messages::mcp_panel_state_ready())));
        assert!(!text.contains(&locale.format(&messages::mcp_panel_no_tools())));
    }
}
