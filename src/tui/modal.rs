//! Shared presentation shell; pages retain ownership of all input and commands.
use super::theme;
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    widgets::{Block, Clear, Paragraph},
};

pub(super) fn area(screen: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(if screen.width > 30 {
        screen.width.saturating_sub(4)
    } else {
        screen.width
    });
    let height = height.min(if screen.height > 10 {
        screen.height.saturating_sub(2)
    } else {
        screen.height
    });
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    )
}

pub(super) fn dim(frame: &mut ratatui::Frame<'_>) {
    let screen = frame.area();
    for y in screen.y..screen.bottom() {
        for x in screen.x..screen.right() {
            frame.buffer_mut()[(x, y)].set_style(
                Style::default()
                    .fg(theme::LINE)
                    .bg(theme::BACKGROUND)
                    .remove_modifier(Modifier::BOLD | Modifier::REVERSED),
            );
        }
    }
}

pub(super) fn panel(frame: &mut ratatui::Frame<'_>, area: Rect, title: &str) -> Rect {
    frame.render_widget(Clear, area);
    frame.render_widget(
        Block::default().style(Style::default().fg(theme::TEXT).bg(theme::PANEL)),
        area,
    );
    let padding = if area.width > 30 { 3 } else { 1 };
    let top = if area.height > 7 { 1 } else { 0 };
    let inner = Rect::new(
        area.x + padding.min(area.width),
        area.y + top,
        area.width.saturating_sub(padding * 2),
        area.height.saturating_sub(top * 2),
    );
    if inner.height == 0 {
        return inner;
    }
    let escape = if inner.width >= 16 { 4 } else { 0 };
    frame.render_widget(
        Paragraph::new(title).style(
            Style::default()
                .fg(theme::TEXT)
                .add_modifier(Modifier::BOLD),
        ),
        Rect::new(inner.x, inner.y, inner.width.saturating_sub(escape), 1),
    );
    if escape > 0 {
        frame.render_widget(
            Paragraph::new("esc").style(Style::default().fg(theme::MUTED)),
            Rect::new(inner.right() - escape, inner.y, escape, 1),
        );
    }
    let header = if inner.height > 6 { 2 } else { 1 };
    Rect::new(
        inner.x,
        inner.y + header,
        inner.width,
        inner.height.saturating_sub(header),
    )
}
