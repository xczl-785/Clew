//! Pure display projection: a stationary text sweep, independent of message lifecycles.
use ratatui::{style::Color, text::Span};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct SweepRow {
    pub offset: usize,
    pub total: usize,
}

fn luminance(distance: f64) -> u8 {
    let sigma = if distance < 0.0 { 2.2 } else { 0.65 };
    (145.0 + 93.0 * (-0.5 * (distance / sigma).powi(2)).exp()).round() as u8
}

impl SweepRow {
    /// Replace foreground only; retain backgrounds, modifiers, content and cell widths.
    /// Coordinates continue across spans and soft wraps, rather than restarting per span.
    pub fn apply(self, spans: &mut Vec<Span<'_>>, elapsed: Duration) {
        let phase = elapsed.as_secs_f64() % 2.5 / 2.5;
        let progress = (phase / 0.84).min(1.0);
        // Prototype units are Chinese characters: two terminal cells per unit.
        let center = -3.0 + (self.total as f64 / 2.0 + 5.0) * progress;
        let mut column = self.offset;
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        let mut projected: Vec<Span<'_>> = Vec::new();
        let mut source = spans.iter();
        let mut span = source.next();
        let mut span_start = 0;
        for (start, grapheme) in text.grapheme_indices(true) {
            let width = grapheme.width();
            let level =
                luminance((column as f64 + width.saturating_sub(1) as f64 / 2.0) / 2.0 - center);
            let end = start + grapheme.len();
            let mut from = start;
            while from < end {
                let current = span.expect("grapheme is covered by source spans");
                let span_end = span_start + current.content.len();
                if from == span_end {
                    span_start = span_end;
                    span = source.next();
                    continue;
                }
                let to = end.min(span_end);
                let style = current.style.fg(Color::Rgb(level, level, level));
                if let Some(previous) = projected
                    .last_mut()
                    .filter(|previous| previous.style == style)
                {
                    previous.content.to_mut().push_str(&text[from..to]);
                } else {
                    projected.push(Span::styled(text[from..to].to_owned(), style));
                }
                from = to;
            }
            column += width;
        }
        *spans = projected;
    }
}

/// Calculated with layout rebuilds only. Per-frame work is restricted to visible text.
pub(super) fn rows(lines: &[super::ConversationLine]) -> Vec<SweepRow> {
    let mut result = vec![SweepRow::default(); lines.len()];
    let mut start = 0;
    while start < lines.len() {
        let identity = lines[start].position;
        let mut end = start;
        let mut total = 0;
        while end < lines.len() && {
            let position = lines[end].position;
            (position.entry, position.part, position.field)
                == (identity.entry, identity.part, identity.field)
        } {
            result[end].offset = total;
            total += if lines[end].spans.is_empty() {
                lines[end].text.width()
            } else {
                lines[end]
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
                    .width()
            };
            end += 1;
        }
        for row in &mut result[start..end] {
            row.total = total;
        }
        start = end;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::{Modifier, Style};

    fn colors(spans: &[Span<'_>]) -> Vec<Color> {
        spans
            .iter()
            .flat_map(|span| span.content.graphemes(true).map(|_| span.style.fg.unwrap()))
            .collect()
    }

    #[test]
    fn sweep_moves_right_with_a_longer_trail_and_repeats_without_hiding() {
        assert_eq!(luminance(0.0), 238);
        assert!(luminance(-2.0) > luminance(2.0));
        assert_eq!(luminance(100.0), 145);
        let geometry = SweepRow {
            offset: 0,
            total: 40,
        };
        let project = |milliseconds| {
            let mut spans = vec![Span::raw("x".repeat(40))];
            geometry.apply(&mut spans, Duration::from_millis(milliseconds));
            colors(&spans)
        };
        let peak = |values: Vec<Color>| {
            values
                .iter()
                .enumerate()
                .max_by_key(|(_, color)| match color {
                    Color::Rgb(level, _, _) => *level,
                    _ => 0,
                })
                .unwrap()
                .0
        };
        assert!(peak(project(500)) < peak(project(1000)));
        assert_eq!(project(500), project(3000));
        assert!(
            project(2400)
                .iter()
                .all(|color| matches!(color, Color::Rgb(level, _, _) if *level >= 145))
        );
    }

    #[test]
    fn span_boundaries_do_not_restart_sweep_or_split_grapheme_brightness() {
        let mut whole = vec![Span::raw("中e\u{301}👩‍💻ab")];
        let mut split = vec![Span::raw("中e"), Span::raw("\u{301}👩"), Span::raw("‍💻ab")];
        let geometry = SweepRow {
            offset: 0,
            total: 7,
        };
        geometry.apply(&mut whole, Duration::from_millis(800));
        geometry.apply(&mut split, Duration::from_millis(800));
        assert_eq!(whole, split);
        assert_eq!(
            whole
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>(),
            "中e\u{301}👩‍💻ab"
        );
        assert_eq!(
            whole.iter().map(|span| span.content.width()).sum::<usize>(),
            7
        );
    }

    #[test]
    fn sweep_preserves_background_modifiers_and_source() {
        let style = Style::default()
            .bg(Color::Blue)
            .add_modifier(Modifier::BOLD | Modifier::ITALIC);
        let mut spans = vec![Span::styled("中文 English", style)];
        SweepRow {
            offset: 0,
            total: 12,
        }
        .apply(&mut spans, Duration::from_millis(700));
        assert_eq!(
            spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>(),
            "中文 English"
        );
        for span in spans {
            assert_eq!(span.style.bg, style.bg);
            assert_eq!(span.style.add_modifier, style.add_modifier);
            assert_eq!(span.style.sub_modifier, style.sub_modifier);
        }
    }

    #[test]
    fn soft_wraps_continue_one_cell_coordinate_space_and_keep_emoji_intact() {
        use crate::tui::{ConversationPosition, MessagePresentation, rendering};
        let source = "中文e\u{301}👩‍💻abcdef";
        let lines = rendering::plain_lines(
            source,
            5,
            ConversationPosition {
                entry: 1,
                part: 0,
                field: 0,
                byte: 0,
            },
            MessagePresentation::Plain,
            true,
        );
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<String>(),
            source
        );
        assert!(lines.iter().any(|line| line.text.contains("👩‍💻")));
        let geometry = rows(&lines);
        let total = source.width();
        let mut joined = Vec::new();
        let mut offset = 0;
        for (line, row) in lines.iter().zip(geometry) {
            assert_eq!(row, SweepRow { offset, total });
            let mut spans = vec![Span::raw(line.text.clone())];
            row.apply(&mut spans, Duration::from_millis(900));
            joined.extend(colors(&spans));
            offset += line.text.width();
        }
        let mut whole = vec![Span::raw(source)];
        SweepRow { offset: 0, total }.apply(&mut whole, Duration::from_millis(900));
        assert_eq!(joined, colors(&whole));
    }
}
