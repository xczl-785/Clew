//! Source-backed terminal projection. Input is a snapshot, never a transport chunk.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthChar;

use super::theme;

#[derive(Clone)]
pub(super) struct MarkdownLine {
    pub spans: Vec<Span<'static>>,
    pub byte: usize,
}

#[derive(Clone)]
struct Glyph {
    character: char,
    style: Style,
    byte: Option<usize>,
}

#[derive(Default)]
struct LogicalLine {
    glyphs: Vec<Glyph>,
    prefix: Vec<Glyph>,
    continuation: Vec<Glyph>,
    byte: usize,
}

#[derive(Default)]
struct Builder {
    lines: Vec<LogicalLine>,
    current: Vec<Glyph>,
    prefix: Vec<Glyph>,
    continuation: Vec<Glyph>,
    fallback: usize,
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
                }),
            }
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
        })
        .collect()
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
    let mut links = Vec::<(String, usize)>::new();
    let mut literal_depth = 0usize;
    let muted = Style::default().fg(theme::MUTED);
    let code_style = Style::default()
        .fg(Color::Rgb(188, 218, 199))
        .bg(Color::Rgb(23, 31, 38));
    let update_prefix =
        |builder: &mut Builder, quote_depth: usize, item_prefix: &str, code: bool| {
            let mut text = "│ ".repeat(quote_depth);
            text.push_str(item_prefix);
            if code {
                text.push_str("│ ");
            }
            builder.prefix = prefix(&text, muted);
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
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        if literal_depth > 0 {
            match event {
                Event::Start(_) => literal_depth += 1,
                Event::End(_) => literal_depth -= 1,
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Table(_) | Tag::FootnoteDefinition(_)) => {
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
                let language = match &kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("code"),
                    CodeBlockKind::Indented => "code",
                };
                builder.text(&format!("┌ {language}"), muted, range.start, false);
                builder.boundary(range.start);
                code = true;
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
                styles.push(code_style);
            }
            Event::End(TagEnd::CodeBlock) => {
                builder.boundary(range.end);
                code = false;
                styles.pop();
                update_prefix(&mut builder, quote_depth, &item_prefix, code);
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
                builder.text("────────", muted, range.start, false);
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
        for glyph in glyphs {
            let size = glyph.character.width().unwrap_or(0);
            if columns + size > usize::from(width) && row_source.is_some() {
                lines.push(project_line(&row, row_source.unwrap_or(fallback)));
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
        lines.push(project_line(&row, row_source.unwrap_or(fallback)));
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
    MarkdownLine { spans, byte }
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
    fn unsupported_tables_html_and_footnotes_keep_visible_source() {
        let source = "| 名称 | 状态 |\n| --- | --- |\n| A | **原文** |\n\n<div>literal</div>\n\n注释[^a]\n\n[^a]: 保留定义\n\n![示意](missing-image.png)";
        let output = text(&render(source, 80));
        for expected in [
            "| --- | --- |",
            "**原文**",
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
