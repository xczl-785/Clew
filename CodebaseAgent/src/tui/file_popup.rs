//! File completion inserts ordinary path text; this popup never reads file contents.
use super::{theme, truncate_columns};
use codebase_agent::{
    file_search::FileMatch,
    i18n::{LocaleSnapshot, messages},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use std::ops::Range;

const MAX_ROWS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileToken {
    range: Range<usize>,
    query: String,
    text: String,
}

fn completion_token(text: &str, cursor: usize, protected: &[Range<usize>]) -> Option<FileToken> {
    if cursor > text.len() || !text.is_char_boundary(cursor) {
        return None;
    }
    let start = text[..cursor]
        .char_indices()
        .rfind(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(offset, ch)| offset + ch.len_utf8());
    let end = cursor
        + text[cursor..]
            .char_indices()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(text.len() - cursor, |(offset, _)| offset);
    let range = start..end;
    let value = &text[range.clone()];
    if !value.starts_with('@')
        || cursor <= start
        || protected
            .iter()
            .any(|bound| bound.start < range.end && range.start < bound.end)
    {
        return None;
    }
    Some(FileToken {
        range,
        query: text[start + 1..cursor].to_owned(),
        text: value.to_owned(),
    })
}

pub(crate) use crate::file_completion_ui::FilePopupStatus;
#[derive(Default)]
pub(crate) struct FilePopup {
    token: Option<FileToken>,
    dismissed: Option<FileToken>,
    rows: Vec<FileMatch>,
    selected: usize,
    status: FilePopupStatus,
    include_ignored: bool,
}

impl FilePopup {
    pub(crate) fn update(&mut self, text: &str, cursor: usize, protected: &[Range<usize>]) {
        let token = completion_token(text, cursor, protected);
        let still_dismissed =
            token
                .as_ref()
                .zip(self.dismissed.as_ref())
                .is_some_and(|(current, dismissed)| {
                    current.range == dismissed.range && current.text == dismissed.text
                });
        if !still_dismissed {
            self.dismissed = None;
        }
        // Matching depends on the query, while insertion always uses the current
        // range. Moving to another occurrence of the same query can reuse rows.
        if token.as_ref().map(|token| &token.query) != self.token.as_ref().map(|token| &token.query)
        {
            self.rows.clear();
            self.selected = 0;
            self.status = if token.as_ref().is_none_or(|token| token.query.is_empty()) {
                FilePopupStatus::Empty
            } else {
                FilePopupStatus::Searching
            };
        }
        self.token = token;
        if !self.is_open() {
            self.include_ignored = false;
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.token.is_some() && self.dismissed.is_none()
    }

    pub(crate) fn query(&self) -> Option<&str> {
        self.token
            .as_ref()
            .filter(|token| self.is_open() && !token.query.is_empty())
            .map(|token| token.query.as_str())
    }

    pub(crate) fn set_results(
        &mut self,
        query: &str,
        rows: Vec<FileMatch>,
        status: FilePopupStatus,
    ) {
        if self.query() != Some(query) {
            return;
        }
        let old = self.rows.get(self.selected).map(|row| row.path.clone());
        self.rows = rows.into_iter().take(MAX_ROWS).collect();
        self.selected = self
            .rows
            .iter()
            .position(|row| Some(&row.path) == old.as_ref())
            .unwrap_or(0);
        self.status = status;
    }

    pub(crate) fn set_status(&mut self, status: FilePopupStatus) {
        self.rows.clear();
        self.selected = 0;
        self.status = status;
    }

    pub(crate) fn selected(&self) -> Option<(Range<usize>, String)> {
        if !self.is_open() {
            return None;
        }
        Some((
            self.token.as_ref()?.range.clone(),
            self.rows.get(self.selected)?.path.clone(),
        ))
    }

    pub(crate) fn dismiss(&mut self) {
        self.dismissed = self.token.clone();
        self.include_ignored = false;
        self.set_status(FilePopupStatus::Empty);
    }

    pub(crate) fn includes_ignored(&self) -> bool {
        self.include_ignored
    }

    pub(crate) fn toggle_ignored(&mut self) {
        self.include_ignored = !self.include_ignored;
        self.set_status(if self.query().is_some() {
            FilePopupStatus::Searching
        } else {
            FilePopupStatus::Empty
        });
    }

    pub(crate) fn previous(&mut self) {
        if !self.rows.is_empty() {
            self.selected = (self.selected + self.rows.len() - 1) % self.rows.len();
        }
    }

    pub(crate) fn next(&mut self) {
        if !self.rows.is_empty() {
            self.selected = (self.selected + 1) % self.rows.len();
        }
    }

    pub(crate) fn height(&self) -> u16 {
        if self.is_open() {
            self.rows.len().max(1) as u16 + 5
        } else {
            0
        }
    }

    pub(crate) fn draw(&self, frame: &mut Frame<'_>, area: Rect, locale: &LocaleSnapshot) {
        if !self.is_open() || area.width == 0 || area.height == 0 {
            return;
        }
        frame.render_widget(Clear, area);
        let block = Block::default()
            .borders(Borders::ALL)
            .title(locale.format(&messages::file_reference_title()))
            .style(Style::default().fg(theme::TEXT).bg(theme::PANEL))
            .border_style(Style::default().fg(theme::LINE));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let count = usize::from(inner.height.saturating_sub(3).max(1));
        let start = self.selected.saturating_add(1).saturating_sub(count);
        let mode = locale.format(&if self.include_ignored {
            messages::file_reference_ignored_included()
        } else {
            messages::file_reference_ignored_excluded()
        });
        let mut lines = vec![Line::styled(
            truncate_columns(&mode, inner.width),
            Style::default().fg(theme::MUTED),
        )];
        for (index, row) in self.rows.iter().enumerate().skip(start).take(count) {
            let style = Style::default()
                .fg(theme::TEXT)
                .bg(if index == self.selected {
                    theme::SELECTED
                } else {
                    theme::PANEL
                });
            let kind = locale.format(&if row.is_directory {
                messages::file_reference_directory()
            } else {
                messages::file_reference_file()
            });
            let prefix = format!(
                "{}[{kind}] ",
                if index == self.selected { "› " } else { "  " }
            );
            let mut spans = vec![Span::styled(prefix.clone(), style.fg(theme::MUTED))];
            let width = inner
                .width
                .saturating_sub(unicode_width::UnicodeWidthStr::width(prefix.as_str()) as u16);
            let path = truncate_columns(&row.path, width);
            for (byte, ch) in path.char_indices() {
                let highlighted = row.indices.contains(&byte);
                spans.push(Span::styled(
                    ch.to_string(),
                    if highlighted {
                        style.fg(theme::ACCENT).add_modifier(Modifier::BOLD)
                    } else {
                        style
                    },
                ));
            }
            lines.push(Line::from(spans).style(style));
        }
        let status = locale.format(&match self.status {
            FilePopupStatus::Empty => messages::file_reference_empty(),
            FilePopupStatus::Searching => messages::file_reference_searching(),
            FilePopupStatus::Ready => messages::file_reference_ready(),
            FilePopupStatus::Limited => messages::file_reference_limited(),
            FilePopupStatus::Restricted => messages::file_reference_restricted(),
            FilePopupStatus::Deferred => messages::file_reference_deferred(),
            FilePopupStatus::Failed => messages::file_reference_failed(),
        });
        if self.rows.is_empty() {
            if matches!(
                self.status,
                FilePopupStatus::Limited | FilePopupStatus::Restricted
            ) {
                lines.push(Line::styled(
                    truncate_columns(
                        &locale.format(&messages::file_reference_ready()),
                        inner.width,
                    ),
                    Style::default().fg(theme::MUTED),
                ));
            }
            lines.push(Line::styled(
                truncate_columns(&status, inner.width),
                Style::default().fg(theme::MUTED),
            ));
        }
        frame.render_widget(
            Paragraph::new(lines),
            Rect::new(
                inner.x,
                inner.y,
                inner.width,
                inner.height.saturating_sub(1).max(1),
            ),
        );
        if inner.height >= 2 {
            let hint = if !matches!(self.status, FilePopupStatus::Empty | FilePopupStatus::Ready) {
                status
            } else {
                locale.format(&messages::file_reference_hint())
            };
            frame.render_widget(
                Paragraph::new(truncate_columns(&hint, inner.width))
                    .style(Style::default().fg(theme::MUTED)),
                Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str) -> FileMatch {
        FileMatch {
            path: path.into(),
            is_directory: false,
            indices: vec![0],
        }
    }

    #[test]
    fn token_uses_full_suffix_and_unicode_byte_range() {
        let text = "查看 @src/main.rs 后文";
        let cursor = text.find("main").unwrap();
        let token = completion_token(text, cursor, &[]).unwrap();
        assert_eq!(&text[token.range], "@src/main.rs");
        assert_eq!(token.query, "src/");
        assert!(completion_token("mail@example.com", 16, &[]).is_none());
        assert!(completion_token("@src", 4, &[0..4]).is_none());
    }

    #[test]
    fn changing_query_invalidates_rows_and_old_results() {
        let mut popup = FilePopup::default();
        popup.update("@sr", 3, &[]);
        popup.set_results("sr", vec![row("src/main.rs")], FilePopupStatus::Ready);
        assert!(popup.selected().is_some());
        popup.update("@te", 3, &[]);
        popup.set_results("sr", vec![row("src/main.rs")], FilePopupStatus::Ready);
        assert!(popup.selected().is_none());
        assert_eq!(popup.query(), Some("te"));
    }

    #[test]
    fn ignored_mode_clears_candidates_and_resets_when_popup_closes() {
        let mut popup = FilePopup::default();
        popup.update("@sr", 3, &[]);
        popup.set_results("sr", vec![row("src/main.rs")], FilePopupStatus::Ready);
        popup.toggle_ignored();
        assert!(popup.includes_ignored());
        assert!(popup.selected().is_none());
        popup.update("@src", 4, &[]);
        assert!(popup.includes_ignored());
        popup.dismiss();
        assert!(!popup.includes_ignored());
        popup.update("text", 4, &[]);
        popup.update("@src", 4, &[]);
        assert!(!popup.includes_ignored());
        assert!(popup.selected().is_none());
        popup.toggle_ignored();
        popup.update("text", 4, &[]);
        assert!(!popup.includes_ignored());
    }

    #[test]
    fn equal_query_at_another_occurrence_reuses_rows_with_current_range() {
        let mut popup = FilePopup::default();
        let text = "@src then @src";
        popup.update(text, 4, &[]);
        popup.set_results("src", vec![row("src/main.rs")], FilePopupStatus::Ready);
        popup.update(text, text.len(), &[]);
        assert_eq!(popup.selected().unwrap(), (10..14, "src/main.rs".into()));
    }

    #[test]
    fn dismissal_lasts_until_token_changes_or_cursor_leaves() {
        let mut popup = FilePopup::default();
        popup.update("@sr", 3, &[]);
        popup.dismiss();
        popup.update("@sr", 3, &[]);
        assert!(!popup.is_open());
        popup.update("@sr", 2, &[]);
        assert!(!popup.is_open());
        popup.update("text", 4, &[]);
        popup.update("@sr", 3, &[]);
        assert!(popup.is_open());
        popup.update("@", 1, &[]);
        assert!(popup.is_open());
        assert!(popup.query().is_none());
    }

    #[test]
    fn candidate_count_navigation_and_narrow_rendering_are_bounded() {
        let mut popup = FilePopup::default();
        popup.update("@src", 4, &[]);
        popup.set_results(
            "src",
            (0..20).map(|n| row(&format!("src/file-{n}.rs"))).collect(),
            FilePopupStatus::Ready,
        );
        popup.previous();
        assert_eq!(popup.selected().unwrap().1, "src/file-7.rs");
        popup.next();
        assert_eq!(popup.selected().unwrap().1, "src/file-0.rs");
        assert_eq!(popup.height(), 13);
        let locale = LocaleSnapshot::new("en").unwrap();
        for (width, height) in [(80, 12), (24, 6), (5, 3), (1, 1)] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| popup.draw(frame, frame.area(), &locale))
                .unwrap();
        }
    }

    #[test]
    fn ignored_mode_remains_visible_in_a_short_popup() {
        let locale = LocaleSnapshot::new("en").unwrap();
        let mut popup = FilePopup::default();
        popup.update("@main", 5, &[]);
        for included in [false, true] {
            if included {
                popup.toggle_ignored();
            }
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(32, 3)).unwrap();
            terminal
                .draw(|frame| popup.draw(frame, frame.area(), &locale))
                .unwrap();
            let text = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(
                text.contains(if included {
                    "F9 ignored files: included"
                } else {
                    "F9 ignored files: excluded"
                }),
                "{text}"
            );
        }
    }

    #[test]
    fn restricted_and_limited_empty_results_remain_distinguishable() {
        let locale = LocaleSnapshot::new("en").unwrap();
        for status in [FilePopupStatus::Limited, FilePopupStatus::Restricted] {
            let mut popup = FilePopup::default();
            popup.update("@missing", 8, &[]);
            popup.set_results("missing", Vec::new(), status);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 5)).unwrap();
            terminal
                .draw(|frame| popup.draw(frame, frame.area(), &locale))
                .unwrap();
            let text = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(text.contains("No matching paths"), "{text}");
            assert!(
                text.contains(if status == FilePopupStatus::Limited {
                    "Search limit reached"
                } else {
                    "permissions"
                }),
                "{text}"
            );
        }
    }

    #[test]
    fn localized_popup_preserves_translations_and_keyboard_symbols() {
        for (id, title, empty) in [
            ("en", "Files and directories", "Type a path after @"),
            ("zh-Hans", "文件与目录", "在 @ 后输入路径片段"),
            ("zh-Hant", "檔案與目錄", "在 @ 後輸入路徑片段"),
        ] {
            let locale = LocaleSnapshot::new(id).unwrap();
            let mut popup = FilePopup::default();
            popup.update("@", 1, &[]);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 6)).unwrap();
            terminal
                .draw(|frame| popup.draw(frame, frame.area(), &locale))
                .unwrap();
            // Read display cells as graphemes, skipping the continuation column
            // of wide characters, as the existing TUI rendering checks do.
            let buffer = terminal.backend().buffer();
            let mut text = String::new();
            for y in 0..6 {
                let mut x = 0;
                while x < 100 {
                    let symbol = buffer[(x, y)].symbol();
                    text.push_str(symbol);
                    x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                }
                text.push('\n');
            }
            assert!(text.contains(title), "{id}: {text}");
            assert!(text.contains(empty), "{id}: {text}");
            assert!(
                text.contains("↑↓") && text.contains("Tab/Enter") && text.contains("Esc"),
                "{id}: {text}"
            );
            // These labels are declarative; literal question marks indicate the
            // lossy resource-writing regression, which Fluent syntax checks miss.
            for message in [
                messages::file_reference_title(),
                messages::file_reference_hint(),
                messages::file_reference_empty(),
                messages::file_reference_searching(),
                messages::file_reference_ready(),
                messages::file_reference_limited(),
                messages::file_reference_restricted(),
                messages::file_reference_deferred(),
                messages::file_reference_failed(),
                messages::file_reference_file(),
                messages::file_reference_directory(),
                messages::file_reference_ignored_excluded(),
                messages::file_reference_ignored_included(),
            ] {
                let value = locale.format(&message);
                assert!(!value.contains(['?', '\u{fffd}']), "{id}: {value}");
            }
        }
    }
}

impl crate::file_completion_ui::FileResults for FilePopup {
    fn query(&self) -> Option<&str> {
        self.query()
    }
    fn includes_ignored(&self) -> bool {
        self.includes_ignored()
    }
    fn set_status(&mut self, status: FilePopupStatus) {
        self.set_status(status)
    }
    fn set_results(&mut self, query: &str, rows: Vec<FileMatch>, status: FilePopupStatus) {
        self.set_results(query, rows, status)
    }
}
