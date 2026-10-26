//! Composer completion owns display selection only; insertion keeps the package identity.
use super::{theme, truncate_columns};
use codebase_agent::{
    i18n::{LocaleSnapshot, messages},
    skills::{SkillEntry, SkillSelection, SkillSource},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use std::ops::Range;

const MAX_ROWS: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SkillToken {
    /// Full token, including the suffix after a cursor positioned in its middle.
    pub range: Range<usize>,
    pub query: String,
}

/// Byte offsets match InputEditor. Bound structured mentions never reopen completion.
pub(super) fn completion_token(
    text: &str,
    cursor: usize,
    bound_ranges: &[Range<usize>],
) -> Option<SkillToken> {
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let name_char = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    let bytes = text.as_bytes();
    let mut start = cursor;
    while start > 0 && name_char(bytes[start - 1]) {
        start -= 1;
    }
    if start == 0 || bytes[start - 1] != b'$' {
        return None;
    }
    start -= 1;
    if start > 0
        && (bytes[start - 1].is_ascii_alphanumeric()
            || matches!(bytes[start - 1], b'_' | b'$' | b'\\'))
    {
        return None;
    }
    let mut end = cursor;
    while end < bytes.len() && name_char(bytes[end]) {
        end += 1;
    }
    let name = &text[start + 1..end];
    // Shell positional/special parameters and uppercase environment variables are inert.
    if !name.is_empty()
        && (!name.as_bytes()[0].is_ascii_alphabetic()
            || (name.chars().any(|ch| ch.is_ascii_uppercase())
                && !name.chars().any(|ch| ch.is_ascii_lowercase())))
    {
        return None;
    }
    if bytes
        .get(end)
        .is_some_and(|byte| matches!(byte, b'{' | b'('))
    {
        return None;
    }
    let range = start..end;
    if bound_ranges
        .iter()
        .any(|bound| bound.start < range.end && range.start < bound.end)
        || !is_prose(text, start)
    {
        return None;
    }
    Some(SkillToken {
        range,
        query: text[start + 1..cursor].to_owned(),
    })
}

// Keep example contexts aligned with the explicit-mention grammar, including paired
// Markdown backtick runs and typographic quotations. State resets on each prose line.
fn is_prose(text: &str, position: usize) -> bool {
    let mut offset = 0;
    let mut fence: Option<(char, usize)> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().unwrap_or(' ');
        let run = trimmed.chars().take_while(|ch| *ch == marker).count();
        let target = position < offset + line.len();
        if let Some((open, length)) = fence {
            if marker == open && run >= length {
                fence = None;
            }
            if target {
                return false;
            }
        } else if matches!(marker, '`' | '~') && run >= 3 {
            fence = Some((marker, run));
            if target {
                return false;
            }
        } else if target {
            if trimmed.starts_with('>') || line.starts_with("    ") || line.starts_with('\t') {
                return false;
            }
            let mut chars = line[..position - offset].chars().peekable();
            let mut code = 0;
            let mut quote = None;
            let mut previous = None;
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    previous = chars.next();
                    continue;
                }
                if ch == '`' {
                    let mut length = 1;
                    while chars.peek() == Some(&'`') {
                        chars.next();
                        length += 1;
                    }
                    if code == 0 {
                        code = length;
                    } else if code == length {
                        code = 0;
                    }
                } else if code == 0 {
                    if quote == Some(ch) {
                        quote = None;
                    } else if quote.is_none() {
                        quote = match ch {
                            '“' => Some('”'),
                            '‘' => Some('’'),
                            '「' => Some('」'),
                            '\'' | '"'
                                if previous
                                    .is_none_or(|old: char| !old.is_ascii_alphanumeric()) =>
                            {
                                Some(ch)
                            }
                            _ => None,
                        };
                    }
                }
                previous = Some(ch);
            }
            return code == 0 && quote.is_none();
        }
        offset += line.len();
    }
    false
}

#[derive(Clone)]
struct Candidate {
    selection: SkillSelection,
    source: SkillSource,
}

#[derive(Default)]
pub(super) struct SkillPopup {
    token: Option<SkillToken>,
    dismissed: Option<SkillToken>,
    rows: Vec<Candidate>,
    selected: usize,
}

impl SkillPopup {
    pub(super) fn update(
        &mut self,
        text: &str,
        cursor: usize,
        bound_ranges: &[Range<usize>],
        entries: Vec<SkillEntry>,
    ) {
        self.update_candidates(
            completion_token(text, cursor, bound_ranges),
            entries
                .into_iter()
                .filter(|entry| entry.enabled)
                .map(|entry| Candidate {
                    selection: SkillSelection::from_entry(&entry),
                    source: entry.source,
                })
                .collect(),
        );
    }

    fn update_candidates(&mut self, token: Option<SkillToken>, candidates: Vec<Candidate>) {
        if token != self.dismissed {
            self.dismissed = None;
        }
        let old_id = self
            .rows
            .get(self.selected)
            .map(|row| row.selection.id.clone());
        let changed = token != self.token;
        self.token = token;
        self.rows.clear();
        let Some(token) = &self.token else {
            self.selected = 0;
            return;
        };
        let mut ranked: Vec<_> = candidates
            .into_iter()
            .enumerate()
            .filter_map(|(order, row)| {
                fuzzy_score(&row.selection.name, &token.query).map(|score| (score, order, row))
            })
            .collect();
        ranked.sort_by_key(|(score, order, _)| (*score, *order));
        self.rows = ranked.into_iter().map(|(_, _, row)| row).collect();
        self.selected = if changed {
            0
        } else {
            self.rows
                .iter()
                .position(|row| Some(&row.selection.id) == old_id.as_ref())
                .unwrap_or(0)
        };
    }

    pub(super) fn is_open(&self) -> bool {
        self.token.is_some() && self.token != self.dismissed
    }

    pub(super) fn dismiss(&mut self) {
        self.dismissed = self.token.clone();
    }

    pub(super) fn previous(&mut self) {
        if !self.rows.is_empty() {
            self.selected = (self.selected + self.rows.len() - 1) % self.rows.len();
        }
    }

    pub(super) fn next(&mut self) {
        if !self.rows.is_empty() {
            self.selected = (self.selected + 1) % self.rows.len();
        }
    }

    pub(super) fn selected(&self) -> Option<(Range<usize>, SkillSelection)> {
        if !self.is_open() {
            return None;
        }
        Some((
            self.token.as_ref()?.range.clone(),
            self.rows.get(self.selected)?.selection.clone(),
        ))
    }

    pub(super) fn height(&self) -> u16 {
        if !self.is_open() {
            0
        } else {
            (self.rows.len().clamp(1, MAX_ROWS) * 2 + 3) as u16
        }
    }

    pub(super) fn draw(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        locale: &LocaleSnapshot,
        title: &str,
        hint: &str,
        no_matches: &str,
    ) {
        if !self.is_open() || area.width == 0 || area.height == 0 {
            return;
        }
        frame.render_widget(Clear, area);
        let block = Block::default()
            .borders(Borders::ALL)
            .title(truncate_columns(title, area.width.saturating_sub(2)))
            .style(Style::default().fg(theme::TEXT).bg(theme::PANEL))
            .border_style(Style::default().fg(theme::LINE));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.height == 0 || inner.width == 0 {
            return;
        }
        let content_height = inner.height.saturating_sub(1).max(1);
        let row_height = if content_height >= 2 { 2 } else { 1 };
        let count = (usize::from(content_height) / row_height).clamp(1, MAX_ROWS);
        let start = self.selected.saturating_add(1).saturating_sub(count);
        let mut lines = Vec::new();
        if self.rows.is_empty() {
            lines.push(Line::styled(
                truncate_columns(no_matches, inner.width),
                Style::default().fg(theme::MUTED),
            ));
        }
        for (index, row) in self.rows.iter().enumerate().skip(start).take(count) {
            let selected = index == self.selected;
            let style = Style::default().fg(theme::TEXT).bg(if selected {
                theme::SELECTED
            } else {
                theme::PANEL
            });
            let source = locale.format(&match row.source {
                SkillSource::User => messages::skills_source_user(),
                SkillSource::Application => messages::skills_source_application(),
                SkillSource::Project => messages::skills_source_project(),
                SkillSource::Extra => messages::skills_source_extra(),
            });
            let duplicate = self.rows.iter().any(|other| {
                other.selection.name == row.selection.name && other.selection.id != row.selection.id
            });
            let identity = if duplicate {
                let path = row
                    .selection
                    .id
                    .parent()
                    .unwrap_or(&row.selection.id)
                    .to_string_lossy();
                format!("{source} · {path}")
            } else {
                source
            };
            // Reserve room for source identity even when a long skill name is clipped.
            let label_width = inner.width.saturating_sub(3).min(inner.width / 2 + 8);
            let label = truncate_columns(
                &format!(
                    "{}${}",
                    if selected { "› " } else { "  " },
                    row.selection.name
                ),
                label_width,
            );
            let remaining = inner
                .width
                .saturating_sub(unicode_width::UnicodeWidthStr::width(label.as_str()) as u16 + 1);
            let identity = tail_columns(&identity, remaining);
            lines.push(
                Line::from(vec![
                    Span::styled(
                        label,
                        style.add_modifier(if selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                    ),
                    Span::styled(format!(" {identity}"), style.fg(theme::MUTED)),
                ])
                .style(style),
            );
            if row_height == 2 {
                lines.push(Line::styled(
                    truncate_columns(
                        &format!("  {}", single_line(&row.selection.description)),
                        inner.width,
                    ),
                    style.fg(theme::MUTED),
                ));
            }
        }
        frame.render_widget(
            Paragraph::new(lines),
            Rect::new(inner.x, inner.y, inner.width, content_height),
        );
        if inner.height > 1 {
            frame.render_widget(
                Paragraph::new(truncate_columns(hint, inner.width))
                    .style(Style::default().fg(theme::MUTED)),
                Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
            );
        }
    }
}

fn single_line(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

fn tail_columns(value: &str, width: u16) -> String {
    use unicode_width::UnicodeWidthChar;
    if unicode_width::UnicodeWidthStr::width(value) <= usize::from(width) {
        return single_line(value);
    }
    if width == 0 {
        return String::new();
    }
    let mut used = 1;
    let mut chars = Vec::new();
    for ch in value.chars().rev() {
        let size = ch.width().unwrap_or(0) as u16;
        if used + size > width {
            break;
        }
        used += size;
        chars.push(ch);
    }
    format!(
        "…{}",
        single_line(&chars.into_iter().rev().collect::<String>())
    )
}

/// Subsequence matching, preferring an exact name, then a prefix, then smaller gaps.
fn fuzzy_score(name: &str, query: &str) -> Option<(u8, usize)> {
    let name = name.to_lowercase();
    let query = query.to_lowercase();
    if name == query {
        return Some((0, 0));
    }
    if name.starts_with(&query) {
        return Some((1, name.len() - query.len()));
    }
    let mut remaining = name.as_str();
    let mut gaps = 0;
    for ch in query.chars() {
        let at = remaining.find(ch)?;
        gaps += at;
        remaining = &remaining[at + ch.len_utf8()..];
    }
    Some((2, gaps))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate(path: &str, name: &str) -> Candidate {
        Candidate {
            selection: SkillSelection {
                id: path.into(),
                name: name.into(),
                description: "Inspect state and ownership".into(),
                allow_implicit_invocation: false,
            },
            source: SkillSource::Project,
        }
    }
    fn token(query: &str) -> Option<SkillToken> {
        Some(SkillToken {
            range: 0..query.len() + 1,
            query: query.into(),
        })
    }
    #[test]
    fn tokens_use_byte_ranges_and_replace_the_entire_middle_token() {
        let text = "请用 $review-code 然后继续";
        let start = text.find('$').unwrap();
        let found = completion_token(text, start + 4, &[]).unwrap();
        assert_eq!(found.range, start..start + "$review-code".len());
        assert_eq!(found.query, "rev");
        assert!(completion_token(text, 1, &[]).is_none());
        assert!(completion_token(text, start + 4, &[found.range]).is_none());
        assert_eq!(completion_token("$", 1, &[]).unwrap().query, "");
    }
    #[test]
    fn shell_parameters_and_example_contexts_are_inert() {
        for text in [
            "$HOME",
            "$1",
            "$_",
            "$-",
            "${HOME}",
            "$(echo)",
            "abc$review",
            "$$review",
            r"\$review",
            "`$review",
            "``$review",
            "'$review",
            "\"$review",
            "“$review",
            "「$review",
            "> $review",
            "    $review",
            "```\n$review",
            "~~~\n$review",
        ] {
            assert!(completion_token(text, text.len(), &[]).is_none(), "{text}");
        }
        for text in [
            "don't lose $review",
            "```\nexample\n```\n$review",
            "Use `$code` then $review",
            "Use “example” then $review",
        ] {
            assert_eq!(
                completion_token(text, text.len(), &[]).unwrap().query,
                "review"
            );
        }
    }
    #[test]
    fn fuzzy_selection_keeps_duplicate_identity_and_wraps() {
        let mut popup = SkillPopup::default();
        popup.update_candidates(
            token("rc"),
            vec![
                candidate("/a/SKILL.md", "review-code"),
                candidate("/b/SKILL.md", "review-code"),
                candidate("/c/SKILL.md", "tests"),
            ],
        );
        assert_eq!(popup.rows.len(), 2);
        popup.previous();
        assert_eq!(
            popup.selected().unwrap().1.id,
            std::path::PathBuf::from("/b/SKILL.md")
        );
        popup.next();
        assert_eq!(
            popup.selected().unwrap().1.id,
            std::path::PathBuf::from("/a/SKILL.md")
        );
        popup.dismiss();
        popup.update_candidates(token("rc"), vec![candidate("/a/SKILL.md", "review-code")]);
        assert!(!popup.is_open());
        popup.update_candidates(token("rev"), vec![candidate("/a/SKILL.md", "review-code")]);
        assert!(popup.is_open());
        popup.update_candidates(None, vec![]);
        popup.update_candidates(token("rev"), vec![]);
        assert!(popup.is_open());
        assert!(popup.selected().is_none());
    }
    #[test]
    fn rendering_is_bounded_and_safe_in_narrow_terminals() {
        let mut popup = SkillPopup::default();
        popup.update_candidates(
            token(""),
            (0..20)
                .map(|n| candidate(&format!("/package-{n}/SKILL.md"), "review-code"))
                .collect(),
        );
        assert_eq!(popup.height(), 15);
        popup.previous();
        let locale = LocaleSnapshot::new("en").unwrap();
        for (width, height) in [(100, 15), (24, 7), (5, 3), (1, 1)] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| {
                    popup.draw(
                        frame,
                        frame.area(),
                        &locale,
                        "Skills",
                        "↑↓ · Tab · Esc",
                        "No matches",
                    )
                })
                .unwrap();
            if width == 100 {
                let text = terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>();
                assert!(text.contains("package-19"));
                assert!(text.contains("Inspect state"));
                assert!(!text.contains("package-0/"));
            }
        }
    }
}
