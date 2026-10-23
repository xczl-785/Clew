//! Source-backed terminal projection. Input is a snapshot, never a transport chunk.
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use std::sync::LazyLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, ThemeSet};
use syntect::parsing::SyntaxSet;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::copy_text::{CopyRow, TableCopy};
use super::theme;

#[derive(Clone)]
pub(super) struct MarkdownLine {
    pub spans: Vec<Span<'static>>,
    pub byte: usize,
    pub copy: CopyRow,
}

#[derive(Clone)]
struct Glyph {
    character: char,
    style: Style,
    byte: Option<usize>,
    copy: bool,
    column: Option<usize>,
}

#[derive(Default)]
struct LogicalLine {
    glyphs: Vec<Glyph>,
    prefix: Vec<Glyph>,
    continuation: Vec<Glyph>,
    byte: usize,
    fill: Option<Style>,
    table: Option<(usize, usize)>,
}

#[derive(Default)]
struct Builder {
    lines: Vec<LogicalLine>,
    current: Vec<Glyph>,
    prefix: Vec<Glyph>,
    continuation: Vec<Glyph>,
    fallback: usize,
    fill: Option<Style>,
    table: Option<(usize, usize)>,
}

impl Builder {
    fn text(&mut self, text: &str, style: Style, byte: usize, exact: bool) {
        for (offset, character) in text.char_indices() {
            let source = if exact { byte + offset } else { byte };
            match character {
                '\n' => self.flush(source),
                '\r' => {}
                '\t' => {
                    for _ in 0..4 {
                        self.current.push(Glyph {
                            character: ' ',
                            style,
                            byte: Some(source),
                            copy: true,
                            column: None,
                        });
                    }
                }
                _ => self.current.push(Glyph {
                    character: if character.is_control() {
                        '\u{fffd}'
                    } else {
                        character
                    },
                    style,
                    byte: Some(source),
                    copy: true,
                    column: None,
                }),
            }
        }
    }

    fn decoration(&mut self, text: &str, style: Style, byte: usize) {
        let start = self.current.len();
        self.text(text, style, byte, false);
        for glyph in &mut self.current[start..] {
            glyph.copy = false;
        }
    }

    fn flush(&mut self, fallback: usize) {
        let glyphs = std::mem::take(&mut self.current);
        let byte = glyphs
            .iter()
            .find_map(|glyph| glyph.byte)
            .unwrap_or(self.fallback);
        self.lines.push(LogicalLine {
            glyphs,
            prefix: self.prefix.clone(),
            continuation: self.continuation.clone(),
            byte,
            fill: self.fill,
            table: self.table,
        });
        self.prefix = self.continuation.clone();
        self.fallback = fallback;
    }

    fn boundary(&mut self, byte: usize) {
        if !self.current.is_empty() {
            self.flush(byte);
        }
        self.fallback = byte;
    }

    fn blank(&mut self, byte: usize) {
        self.boundary(byte);
        if self
            .lines
            .last()
            .is_some_and(|line| !line.glyphs.is_empty())
        {
            self.lines.push(LogicalLine {
                byte,
                ..LogicalLine::default()
            });
        }
    }
}

fn prefix(text: &str, style: Style) -> Vec<Glyph> {
    text.chars()
        .map(|character| Glyph {
            character,
            style,
            byte: None,
            copy: false,
            column: None,
        })
        .collect()
}

// Generated rows retain the original row's position: wrapping different columns
// must not make reading anchors run backwards through the source.
fn table<'a>(
    builder: &mut Builder,
    source: &str,
    start: usize,
    width: usize,
    align: &[Alignment],
    events: impl Iterator<Item = (Event<'a>, std::ops::Range<usize>)>,
) {
    let mut rows = Vec::<(usize, Vec<String>)>::new();
    let mut row = (start, Vec::<String>::new());
    let mut links = Vec::new();
    for (event, range) in events {
        match event {
            Event::Start(Tag::TableHead | Tag::TableRow) => row = (range.start, Vec::new()),
            Event::Start(Tag::TableCell) => row.1.push(String::new()),
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                if let Some(cell) = row.1.last_mut() {
                    cell.push_str(&text);
                }
            }
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                links.push(dest_url)
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let (Some(cell), Some(url)) = (row.1.last_mut(), links.pop()) {
                    cell.push_str(&format!(" ({url})"));
                }
            }
            Event::FootnoteReference(_) => {
                if let Some(cell) = row.1.last_mut() {
                    cell.push_str(&source[range]);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(cell) = row.1.last_mut() {
                    cell.push(' ');
                }
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => rows.push(std::mem::take(&mut row)),
            _ => {}
        }
    }
    let Some((_, headers)) = rows.first() else {
        return;
    };
    let count = headers.len();
    if count == 0 {
        return;
    }
    let muted = Style::default().fg(theme::MUTED);
    let header_style = Style::default()
        .fg(theme::ACCENT)
        .add_modifier(Modifier::BOLD);
    let normal = Style::default().fg(theme::TEXT);
    let stacked = width < count * 4 + (count - 1) * 3;
    if stacked {
        for (byte, cells) in rows.iter().skip(1) {
            builder.blank(*byte);
            for (index, value) in cells.iter().enumerate() {
                builder.text(
                    &format!("{}：", headers.get(index).map_or("", String::as_str)),
                    header_style,
                    *byte,
                    false,
                );
                builder.boundary(*byte);
                builder.text(value, normal, *byte, false);
                builder.boundary(*byte);
            }
        }
        // A header-only table still carries information.
        if rows.len() == 1 {
            for header in headers {
                builder.text(header, header_style, start, false);
                builder.boundary(start);
            }
        }
        return;
    }
    let mut widths = (0..count)
        .map(|column| {
            rows.iter()
                .map(|(_, cells)| cells.get(column).map_or(0, |v| v.width()))
                .max()
                .unwrap_or(0)
                .clamp(4, 64)
        })
        .collect::<Vec<_>>();
    let budget = width - (count - 1) * 3;
    while widths.iter().sum::<usize>() > budget {
        let column = (0..count).max_by_key(|index| widths[*index]).unwrap();
        widths[column] -= 1;
    }
    for (row_index, (byte, cells)) in rows.iter().enumerate() {
        let wrapped = (0..count)
            .map(|column| {
                let value = cells.get(column).map_or("", String::as_str);
                let lines = render_plain_cell(value, widths[column]);
                if lines.is_empty() {
                    vec![String::new()]
                } else {
                    lines
                }
            })
            .collect::<Vec<_>>();
        builder.table = Some((*byte, count));
        for visual_row in 0..wrapped.iter().map(Vec::len).max().unwrap_or(1) {
            for column in 0..count {
                if column > 0 {
                    builder.decoration(" │ ", muted, *byte);
                }
                let value = wrapped[column].get(visual_row).map_or("", String::as_str);
                let padding = widths[column].saturating_sub(value.width());
                let left = match align.get(column) {
                    Some(Alignment::Right) => padding,
                    Some(Alignment::Center) => padding / 2,
                    _ => 0,
                };
                builder.decoration(
                    &" ".repeat(left),
                    if row_index == 0 { header_style } else { normal },
                    *byte,
                );
                let begin = builder.current.len();
                builder.text(
                    value,
                    if row_index == 0 { header_style } else { normal },
                    *byte,
                    false,
                );
                for glyph in &mut builder.current[begin..] {
                    glyph.column = Some(column);
                }
                builder.decoration(
                    &" ".repeat(padding - left),
                    if row_index == 0 { header_style } else { normal },
                    *byte,
                );
            }
            builder.boundary(*byte);
        }
        builder.table = None;
        if row_index == 0 {
            builder.decoration(
                &widths
                    .iter()
                    .map(|size| "─".repeat(*size))
                    .collect::<Vec<_>>()
                    .join("─┼─"),
                muted,
                *byte,
            );
            builder.boundary(*byte);
        }
    }
}

fn render_plain_cell(value: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut row = String::new();
    let mut columns = 0;
    for character in value.chars() {
        let character = if character.is_control() {
            ' '
        } else {
            character
        };
        let character = if character.width().unwrap_or(0) > width {
            '\u{fffd}'
        } else {
            character
        };
        let size = character.width().unwrap_or(0);
        if columns + size > width {
            rows.push(std::mem::take(&mut row));
            columns = 0;
        }
        row.push(character);
        columns += size;
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows
}

// Color the existing logical glyphs before wrapping. Their source positions and
// container decoration stay untouched; parser state lives only within this block.
fn highlight_code(lines: &mut [LogicalLine], language: &str) {
    static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
    static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);
    let Some(syntax) = SYNTAXES.find_syntax_by_token(language) else {
        return;
    };
    let Some(theme) = THEMES.themes.get("base16-ocean.dark") else {
        return;
    };
    let mut highlighter = HighlightLines::new(syntax, theme);
    for line in lines {
        let mut text = line
            .glyphs
            .iter()
            .map(|glyph| glyph.character)
            .collect::<String>();
        text.push('\n');
        let Ok(tokens) = highlighter.highlight_line(&text, &SYNTAXES) else {
            // A malformed/incomplete snapshot remains readable in plain color.
            return;
        };
        let mut glyphs = line.glyphs.iter_mut();
        for (token_style, token) in tokens {
            let mut style = Style::default()
                .fg(Color::Rgb(
                    token_style.foreground.r,
                    token_style.foreground.g,
                    token_style.foreground.b,
                ))
                .bg(theme::COMPOSER);
            for (font, modifier) in [
                (FontStyle::BOLD, Modifier::BOLD),
                (FontStyle::ITALIC, Modifier::ITALIC),
                (FontStyle::UNDERLINE, Modifier::UNDERLINED),
            ] {
                if token_style.font_style.contains(font) {
                    style = style.add_modifier(modifier);
                }
            }
            for _ in token.chars() {
                if let Some(glyph) = glyphs.next() {
                    glyph.style = style;
                }
            }
        }
    }
}

pub(super) fn render(source: &str, width: u16) -> Vec<MarkdownLine> {
    if width == 0 {
        return Vec::new();
    }
    let mut builder = Builder::default();
    let mut styles = vec![Style::default().fg(theme::TEXT)];
    let mut lists = Vec::<Option<u64>>::new();
    let mut quote_depth = 0;
    let mut item_prefix = String::new();
    let mut code = false;
    let mut code_block = None::<(usize, String)>;
    let mut links = Vec::<(String, usize)>::new();
    let mut literal_depth = 0usize;
    let muted = Style::default().fg(theme::MUTED);
    let code_style = Style::default()
        .fg(Color::Rgb(188, 218, 199))
        .bg(theme::COMPOSER);
    let update_prefix =
        |builder: &mut Builder, quote_depth: usize, item_prefix: &str, code: bool| {
            let mut text = "│ ".repeat(quote_depth);
            text.push_str(item_prefix);
            if code {
                text.push_str("│ ");
            }
            builder.prefix = prefix(&text, muted);
            let start = quote_depth * 2
                + item_prefix
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .count();
            let end = quote_depth * 2 + item_prefix.chars().count();
            for glyph in &mut builder.prefix[start..end] {
                glyph.copy = true;
            }
            let mut continuation = "│ ".repeat(quote_depth);
            continuation.push_str(&" ".repeat(item_prefix.chars().count()));
            if code {
                continuation.push_str("│ ");
            }
            builder.continuation = prefix(&continuation, muted);
        };
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH;
    let mut events = Parser::new_ext(source, options).into_offset_iter();
    while let Some((event, range)) = events.next() {
        if literal_depth > 0 {
            match event {
                Event::Start(_) => literal_depth += 1,
                Event::End(_) => literal_depth -= 1,
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Table(align)) => {
                builder.blank(range.start);
                let decoration = builder
                    .prefix
                    .iter()
                    .map(|glyph| glyph.character.width().unwrap_or(0))
                    .sum::<usize>();
                table(
                    &mut builder,
                    source,
                    range.start,
                    usize::from(width).saturating_sub(decoration).max(1),
                    &align,
                    events
                        .by_ref()
                        .take_while(|(event, _)| !matches!(event, Event::End(TagEnd::Table))),
                );
                builder.blank(range.end);
            }
            Event::Start(Tag::FootnoteDefinition(_)) => {
                builder.blank(range.start);
                builder.text(&source[range.clone()], muted, range.start, true);
                builder.blank(range.end);
                literal_depth = 1;
            }
            Event::Start(Tag::Heading { .. }) => {
                builder.blank(range.start);
                styles.push(
                    Style::default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD),
                );
            }
            Event::End(TagEnd::Heading(_)) => {
                builder.blank(range.end);
                styles.pop();
            }
            Event::Start(Tag::Paragraph) => builder.boundary(range.start),
            Event::End(TagEnd::Paragraph) => {
                if lists.is_empty() {
                    builder.blank(range.end);
                } else {
                    builder.boundary(range.end);
                    item_prefix = " ".repeat(item_prefix.chars().count());
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                builder.boundary(range.start);
                quote_depth += 1;
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                builder.boundary(range.end);
                quote_depth -= 1;
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
                builder.blank(range.end);
            }
            Event::Start(Tag::List(start)) => {
                builder.boundary(range.start);
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                builder.boundary(range.end);
                lists.pop();
                item_prefix = "  ".repeat(lists.len());
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
                if lists.is_empty() {
                    builder.blank(range.end);
                }
            }
            Event::Start(Tag::Item) => {
                builder.boundary(range.start);
                let marker = match lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}. ");
                        *number += 1;
                        marker
                    }
                    _ => "• ".to_owned(),
                };
                item_prefix = format!("{}{}", "  ".repeat(lists.len().saturating_sub(1)), marker);
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
            }
            Event::End(TagEnd::Item) => builder.boundary(range.end),
            Event::Start(Tag::CodeBlock(kind)) => {
                builder.blank(range.start);
                builder.fill = Some(code_style);
                let language = match &kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("code"),
                    CodeBlockKind::Indented => "code",
                };
                builder.decoration(&format!("┌ {language}"), muted, range.start);
                builder.boundary(range.start);
                code_block = Some((builder.lines.len(), language.to_owned()));
                code = true;
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
                styles.push(code_style);
            }
            Event::End(TagEnd::CodeBlock) => {
                builder.boundary(range.end);
                if let Some((start, language)) = code_block.take() {
                    highlight_code(&mut builder.lines[start..], &language);
                }
                code = false;
                styles.pop();
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
                builder.decoration("└", muted, range.end);
                builder.boundary(range.end);
                // The closing border belongs to the same filled code block.
                builder.fill = None;
                builder.blank(range.end);
            }
            Event::Start(Tag::Strong) => styles.push(
                styles
                    .last()
                    .copied()
                    .unwrap_or_default()
                    .add_modifier(Modifier::BOLD),
            ),
            Event::Start(Tag::Emphasis) => styles.push(
                styles
                    .last()
                    .copied()
                    .unwrap_or_default()
                    .add_modifier(Modifier::ITALIC),
            ),
            Event::Start(Tag::Strikethrough) => styles.push(
                styles
                    .last()
                    .copied()
                    .unwrap_or_default()
                    .add_modifier(Modifier::CROSSED_OUT),
            ),
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                links.push((dest_url.to_string(), range.end));
                styles.push(
                    styles
                        .last()
                        .copied()
                        .unwrap_or_default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::UNDERLINED),
                );
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((url, end)) = links.pop() {
                    builder.text(&format!(" ({url})"), *styles.last().unwrap(), end, false);
                }
                styles.pop();
            }
            Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough) => {
                styles.pop();
            }
            Event::Text(text) => builder.text(
                &text,
                *styles.last().unwrap(),
                range.start,
                source[range.clone()] == *text,
            ),
            Event::Code(text) => {
                let offset = source[range.clone()].find(text.as_ref());
                builder.text(
                    &text,
                    code_style,
                    range.start + offset.unwrap_or(0),
                    offset.is_some(),
                );
            }
            Event::SoftBreak => builder.text(" ", *styles.last().unwrap(), range.start, false),
            Event::HardBreak => builder.flush(range.end),
            Event::Html(text) | Event::InlineHtml(text) => {
                builder.text(&text, muted, range.start, source[range.clone()] == *text)
            }
            Event::End(TagEnd::HtmlBlock) => builder.blank(range.end),
            Event::Rule => {
                builder.blank(range.start);
                builder.decoration("────────", muted, range.start);
                builder.blank(range.end);
            }
            Event::TaskListMarker(checked) => builder.text(
                if checked { "[x] " } else { "[ ] " },
                *styles.last().unwrap(),
                range.start,
                false,
            ),
            Event::FootnoteReference(_) => {
                builder.text(&source[range.clone()], muted, range.start, true)
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => {
                builder.text(&text, muted, range.start, false)
            }
            _ => {}
        }
    }
    builder.boundary(source.len());
    if let Some((start, language)) = code_block {
        highlight_code(&mut builder.lines[start..], &language);
    }
    while builder
        .lines
        .last()
        .is_some_and(|line| line.glyphs.is_empty())
    {
        builder.lines.pop();
    }
    let mut lines = Vec::new();
    for LogicalLine {
        glyphs,
        mut prefix,
        mut continuation,
        byte: fallback,
        fill,
        table,
    } in builder.lines
    {
        // A narrow pane still leaves a column for content. Prefix decoration may shrink.
        while prefix
            .iter()
            .map(|glyph| glyph.character.width().unwrap_or(0))
            .sum::<usize>()
            >= usize::from(width)
        {
            prefix.pop();
        }
        let prefix_width = prefix
            .iter()
            .map(|glyph| glyph.character.width().unwrap_or(0))
            .sum::<usize>();
        while continuation
            .iter()
            .map(|glyph| glyph.character.width().unwrap_or(0))
            .sum::<usize>()
            > prefix_width
        {
            continuation.pop();
        }
        let mut row = prefix.clone();
        let mut columns = prefix_width;
        let mut row_source = None;
        let mut joined = false;
        for glyph in glyphs {
            let size = glyph.character.width().unwrap_or(0);
            if columns + size > usize::from(width) && row_source.is_some() {
                lines.push(project_filled_line(
                    &row,
                    row_source.unwrap_or(fallback),
                    fill,
                    width,
                    joined,
                    table,
                ));
                joined = true;
                row = continuation.clone();
                columns = prefix_width;
                row_source = None;
            }
            row_source = row_source.or(glyph.byte);
            // A wide glyph cannot fit in a one-column pane; retain a visible replacement.
            let glyph = if size > usize::from(width).saturating_sub(prefix_width) {
                Glyph {
                    character: '\u{fffd}',
                    ..glyph
                }
            } else {
                glyph
            };
            columns += glyph.character.width().unwrap_or(0);
            row.push(glyph);
        }
        lines.push(project_filled_line(
            &row,
            row_source.unwrap_or(fallback),
            fill,
            width,
            joined,
            table,
        ));
    }
    lines
}

fn project_line(glyphs: &[Glyph], byte: usize) -> MarkdownLine {
    let mut spans = Vec::<Span<'static>>::new();
    for glyph in glyphs {
        if let Some(span) = spans.last_mut()
            && span.style == glyph.style
        {
            span.content.to_mut().push(glyph.character);
        } else {
            spans.push(Span::styled(glyph.character.to_string(), glyph.style));
        }
    }
    MarkdownLine {
        spans,
        byte,
        copy: CopyRow::default(),
    }
}

fn project_filled_line(
    glyphs: &[Glyph],
    byte: usize,
    fill: Option<Style>,
    width: u16,
    joined: bool,
    table: Option<(usize, usize)>,
) -> MarkdownLine {
    let mut line = project_line(glyphs, byte);
    let mut copy = CopyRow {
        joined,
        present: glyphs.is_empty()
            || glyphs.iter().all(|g| g.byte.is_none())
            || glyphs.iter().any(|g| g.copy),
        ..CopyRow::default()
    };
    let mut display_column = 0u16;
    let mut fragments = Vec::<(u16, String, Option<usize>)>::new();
    for glyph in glyphs {
        if glyph.copy {
            if let Some((_, text, column)) = fragments.last_mut()
                && !text.is_empty()
                && *column == glyph.column
            {
                text.push(glyph.character);
            } else {
                fragments.push((display_column, glyph.character.to_string(), glyph.column));
            }
        } else {
            fragments.push((display_column, String::new(), None));
        }
        display_column = display_column.saturating_add(glyph.character.width().unwrap_or(0) as u16);
    }
    if let Some((row, count)) = table {
        let mut columns = Vec::new();
        for column in 0..count {
            if column > 0 {
                copy.text.push('\t');
            }
            let start = copy.text.len();
            for (x, text, cell) in &fragments {
                if *cell == Some(column) {
                    copy.append(text, *x);
                }
            }
            columns.push(start..copy.text.len());
        }
        copy.table = Some(TableCopy { row, columns });
        copy.joined = false;
        copy.present = true;
    } else {
        for (x, text, _) in fragments {
            copy.append(&text, x);
        }
    }
    line.copy = copy;
    if let Some(style) = fill {
        for span in &mut line.spans {
            span.style = span.style.bg(theme::COMPOSER);
        }
        let columns = glyphs
            .iter()
            .map(|glyph| glyph.character.width().unwrap_or(0))
            .sum::<usize>();
        line.spans.push(Span::styled(
            " ".repeat(usize::from(width).saturating_sub(columns)),
            style,
        ));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    fn text(lines: &[MarkdownLine]) -> String {
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn copied(lines: &[MarkdownLine]) -> String {
        let mut result = String::new();
        let mut present = false;
        for line in lines.iter().filter(|line| line.copy.present) {
            if present && !line.copy.joined {
                result.push('\n');
            }
            result.push_str(&line.copy.text);
            present = true;
        }
        result
    }

    #[test]
    fn copy_code_joins_soft_wraps_preserves_indent_and_hard_empty_rows() {
        let lines = render("```text\n  abcdefghijkl\n\n  end\n```", 8);
        assert_eq!(copied(&lines), "  abcdefghijkl\n\n  end");
        let first = lines
            .iter()
            .find(|line| line.copy.text.starts_with("  abc"))
            .unwrap();
        assert_eq!(first.copy.cells[0].0, 2);
        assert!(lines.iter().any(|line| line.copy.joined));
    }

    #[test]
    fn copy_markdown_uses_visible_semantics_without_container_markers() {
        let lines = render("> **bold** and `code`  \n> next\n\n1. item", 60);
        assert_eq!(copied(&lines), "bold and code\nnext\n\n1. item");
        assert_eq!(lines[0].copy.cells[0].0, 2);
    }

    #[test]
    fn copy_table_keeps_column_fragments_separate_without_alignment_padding() {
        let lines = render("| A | B |\n|---|---:|\n| abcdefghij | xyzzzzzzzz |", 13);
        let body = lines
            .iter()
            .filter(|line| line.copy.table.as_ref().is_some_and(|table| table.row > 0))
            .collect::<Vec<_>>();
        let mut columns = [String::new(), String::new()];
        for line in body {
            let table = line.copy.table.as_ref().unwrap();
            assert_eq!(table.columns.len(), 2);
            for (column, range) in table.columns.iter().enumerate() {
                columns[column].push_str(&line.copy.text[range.clone()]);
            }
            assert!(!line.copy.joined);
            for (_, cell) in &line.copy.cells {
                assert!(
                    table
                        .columns
                        .iter()
                        .any(|column| cell.start >= column.start && cell.end <= column.end)
                );
            }
        }
        assert_eq!(columns, ["abcdefghij", "xyzzzzzzzz"]);
    }

    fn foreground_at(lines: &[MarkdownLine], needle: &str) -> Option<Color> {
        for line in lines {
            let value = text(std::slice::from_ref(line));
            if let Some(mut offset) = value.find(needle) {
                for span in &line.spans {
                    if offset < span.content.len() {
                        return span.style.fg;
                    }
                    offset -= span.content.len();
                }
            }
        }
        None
    }

    #[test]
    fn fenced_code_highlights_tokens_and_keeps_multiline_parser_state() {
        for language in ["rust", "rs", "Rust"] {
            let source = format!(
                "```{language}\nlet message = \"hello\";\n/* comment\ncontinued */\nlet count = 42;\n``` "
            );
            let lines = render(&source, 60);
            assert_ne!(foreground_at(&lines, "let"), foreground_at(&lines, "hello"));
            assert_ne!(
                foreground_at(&lines, "hello"),
                foreground_at(&lines, "comment")
            );
            assert_eq!(
                foreground_at(&lines, "comment"),
                foreground_at(&lines, "continued")
            );
            assert_eq!(
                foreground_at(&lines, "let"),
                foreground_at(&lines, "let count")
            );
        }
    }

    #[test]
    fn unknown_and_unspecified_code_keep_plain_color_and_inline_code_is_plain() {
        for fence in ["```", "```unrecognized-language"] {
            let source = format!("{fence}\nlet message = \"hello\";\n```");
            let lines = render(&source, 60);
            assert_eq!(
                foreground_at(&lines, "let"),
                Some(Color::Rgb(188, 218, 199))
            );
            assert_eq!(foreground_at(&lines, "hello"), foreground_at(&lines, "let"));
        }
        assert_eq!(
            foreground_at(&render("`let message`", 60), "let"),
            Some(Color::Rgb(188, 218, 199))
        );
    }

    #[test]
    fn common_fence_languages_highlight_without_leaking_state_between_blocks() {
        for (language, code, first, second) in [
            (
                "python",
                "def main():\n    return \"hello\"",
                "def",
                "hello",
            ),
            ("js", "const message = \"hello\";", "const", "hello"),
            ("json", "{\"message\": 42}", "message", "42"),
            ("sh", "echo \"hello\" # comment", "hello", "comment"),
            ("cpp", "int count = 42; // comment", "int", "comment"),
        ] {
            let lines = render(&format!("```{language}\n{code}\n```"), 60);
            let first_style = foreground_at(&lines, first).unwrap();
            let second_style = foreground_at(&lines, second).unwrap();
            assert_ne!(first_style, second_style, "{language}");
        }
        let lines = render(
            "```rust\n/* unfinished comment\n```\n\n```rust\nlet count = 42;\n```",
            60,
        );
        assert_ne!(
            foreground_at(&lines, "unfinished"),
            foreground_at(&lines, "let")
        );
        let incomplete = render("```rust\nlet message = \"hello", 60);
        assert_ne!(
            foreground_at(&incomplete, "let"),
            foreground_at(&incomplete, "hello")
        );
    }

    #[test]
    fn highlighted_nested_code_preserves_unicode_wrapping_background_and_anchors() {
        let source = "> - example\n>\n>   ```rust\n>   let message = \"中文🙂中文🙂\";\n>\n>   // comment\n>   ```";
        let lines = render(source, 18);
        assert!(lines.windows(2).all(|pair| pair[0].byte <= pair[1].byte));
        for line in &lines {
            assert!(source.is_char_boundary(line.byte));
            assert!(text(std::slice::from_ref(line)).width() <= 18);
        }
        let body: Vec<_> = lines
            .iter()
            .filter(|line| {
                line.spans
                    .iter()
                    .any(|span| span.style.bg == Some(theme::COMPOSER))
            })
            .collect();
        assert!(body.iter().all(|line| {
            line.spans
                .iter()
                .all(|span| span.style.bg == Some(theme::COMPOSER))
        }));
        let plain = source.replace("```rust", "```none");
        let plain_lines = render(&plain, 18);
        // Fence labels have equal width; highlighted body retains the same source rows.
        assert_eq!(
            lines.iter().map(|line| line.byte).collect::<Vec<_>>(),
            plain_lines.iter().map(|line| line.byte).collect::<Vec<_>>()
        );
        assert_ne!(foreground_at(&lines, "let"), foreground_at(&lines, "中文"));
    }

    #[test]
    fn semantic_styles_code_indent_links_and_nested_lists_are_readable() {
        let source = "# 标题\n\n**重点** 与 *斜体* 和 `inline`。\n\n> 引用\n\n3. 第一项\n   - 子项很长需要自动换行以检查续行缩进中文\n4. 第二项\n\n[文档](https://example.test/docs)\n\n```rust\n  fn main() {\n    run();\n  }\n```";
        let lines = render(source, 40);
        let output = text(&lines);
        assert!(output.contains("标题") && !output.contains("# 标题"));
        assert!(output.contains("3. 第一项") && output.contains("4. 第二项"));
        assert!(output.contains("• 子项") && output.matches('•').count() == 1);
        assert!(output.contains("│   fn main()"));
        assert!(output.contains("https://example.test/docs"));
        let spans = lines
            .iter()
            .flat_map(|line| &line.spans)
            .collect::<Vec<_>>();
        assert!(spans.iter().any(|span| span.content.contains("重点")
            && span.style.add_modifier.contains(Modifier::BOLD)));
        assert!(spans.iter().any(|span| span.content.contains("斜体")
            && span.style.add_modifier.contains(Modifier::ITALIC)));
        assert!(
            spans
                .iter()
                .any(|span| span.content.contains("inline") && span.style.bg.is_some())
        );
        for line in &lines {
            let text = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>();
            assert!(text.width() <= 40);
            assert!(source.is_char_boundary(line.byte));
        }
        assert!(lines.windows(2).all(|pair| pair[0].byte <= pair[1].byte));
    }

    #[test]
    fn tables_render_values_and_html_and_footnotes_keep_visible_source() {
        let source = "| 名称 | 状态 |\n| --- | --- |\n| A | **原文** |\n\n<div>literal</div>\n\n注释[^a]\n\n[^a]: 保留定义\n\n![示意](missing-image.png)";
        let output = text(&render(source, 80));
        for expected in [
            "名称",
            "原文",
            "<div>literal</div>",
            "[^a]",
            "保留定义",
            "missing-image.png",
            "示意",
        ] {
            assert!(output.contains(expected), "missing {expected}: {output}");
        }
    }

    #[test]
    fn tables_align_unicode_and_stack_without_losing_values_or_anchors() {
        let source = "| 名称 | 状态 |\n| --- | ---: |\n| 中文 | 已完成 |\n| ABC | 等待 |";
        for width in [1, 2, 8, 16, 40, 80] {
            let lines = render(source, width);
            assert!(lines.windows(2).all(|pair| pair[0].byte <= pair[1].byte));
            for line in &lines {
                assert!(source.is_char_boundary(line.byte));
                let value = text(std::slice::from_ref(line));
                assert!(value.width() <= usize::from(width), "{width}: {value}");
            }
            if width >= 8 {
                let output = text(&lines);
                for value in ["中文", "已完成", "ABC", "等待"] {
                    assert!(output.contains(value), "{width}: {output}");
                }
            }
        }
        let wide = text(&render(source, 40));
        assert!(wide.contains(" │ "));
        assert!(!wide.contains("---:"));
        assert!(text(&render(source, 8)).contains("名称："));
    }

    #[test]
    fn nested_table_keeps_links_and_empty_code_rows_keep_panel_background() {
        let source = "> | 名称 | 地址 |\n> | --- | --- |\n> | **入口** | [文档](https://example.test/path) |\n\n```rust\n  first();\n\n  last();\n```";
        let lines = render(source, 60);
        let output = text(&lines);
        assert!(output.contains("入口") && output.contains("https://example.test/path"));
        assert!(lines.windows(2).all(|pair| pair[0].byte <= pair[1].byte));
        let first = lines
            .iter()
            .position(|line| text(std::slice::from_ref(line)).contains("first();"))
            .unwrap();
        let last = lines
            .iter()
            .position(|line| text(std::slice::from_ref(line)).contains("last();"))
            .unwrap();
        for line in &lines[first..=last] {
            assert_eq!(text(std::slice::from_ref(line)).width(), 60);
            assert!(
                line.spans
                    .iter()
                    .all(|span| span.style.bg == Some(theme::COMPOSER))
            );
        }
        assert!(output.contains('└'));
    }

    #[test]
    fn arbitrary_utf8_snapshot_prefixes_are_bounded_and_source_backed() {
        let samples = [
            "# 中文标题\n\n**强调** [链接](https://example.test)\n\n```rust\n  let x = \"🙂\";\n```",
            "> ```text\n> 长代码中文 & entity\n> 第二行\n> ```\n\n&amp; \\*literal\\*",
            "Heading\n---\n\n- [x] 任务\n  - nested\n\n| A | B |\n| - | - |\n| value | value |",
        ];
        for source in samples {
            for end in source
                .char_indices()
                .map(|(byte, _)| byte)
                .chain([source.len()])
            {
                let source = &source[..end];
                for width in [1, 2, 8, 23, 80] {
                    let lines = render(source, width);
                    for line in &lines {
                        assert!(line.byte <= source.len() && source.is_char_boundary(line.byte));
                        assert!(
                            line.spans
                                .iter()
                                .map(|span| span.content.as_ref())
                                .collect::<String>()
                                .width()
                                <= usize::from(width)
                        );
                    }
                    assert!(
                        lines.windows(2).all(|pair| pair[0].byte <= pair[1].byte),
                        "out of order: {source:?}, width {width}"
                    );
                }
            }
        }
    }
}
