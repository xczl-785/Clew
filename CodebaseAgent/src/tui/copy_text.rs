//! Copy semantics produced alongside layout, before decoration is painted.
use ratatui::{style::Style, text::Span};
use std::ops::Range;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug, Default)]
pub(super) struct TableCopy {
    pub row: usize,
    pub columns: Vec<Range<usize>>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct CopyRow {
    pub text: String,
    pub cells: Vec<(u16, Range<usize>)>,
    pub joined: bool,
    pub present: bool,
    pub table: Option<TableCopy>,
}

impl CopyRow {
    pub fn plain(text: &str, joined: bool) -> Self {
        let mut row = Self {
            joined,
            present: true,
            ..Self::default()
        };
        row.append(text, 0);
        row
    }

    pub fn append(&mut self, text: &str, column: u16) {
        let span = Span::raw(text);
        let mut column = column;
        for glyph in span.styled_graphemes(Style::default()) {
            let start = self.text.len();
            self.text.push_str(glyph.symbol);
            self.cells.push((column, start..self.text.len()));
            column = column.saturating_add(glyph.symbol.width() as u16);
        }
    }

    pub fn shift(mut self, columns: u16) -> Self {
        for (column, _) in &mut self.cells {
            *column = column.saturating_add(columns);
        }
        self
    }
}
