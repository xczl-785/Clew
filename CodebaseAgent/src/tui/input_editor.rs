use crossterm::event::KeyCode;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
pub(super) struct InputEditor {
    pub(super) text: String,
    pub(super) cursor_byte: usize,
    pub(super) preferred_column: Option<usize>,
    pub(super) viewport_row: usize,
    pub(super) selection: Option<Selection>,
}

impl From<String> for InputEditor {
    fn from(text: String) -> Self {
        Self {
            cursor_byte: text.len(),
            text,
            ..Self::default()
        }
    }
}

pub(super) struct InputRow {
    pub(super) start: usize,
    pub(super) end: usize,
}

impl InputEditor {
    pub(super) fn insert(&mut self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let clean = normalized.chars().fold(String::new(), |mut output, ch| {
            if ch == '\t' {
                output.push_str("    ");
            } else if ch == '\n' || !ch.is_control() {
                output.push(ch);
            }
            output
        });
        self.delete_selection();
        self.text.insert_str(self.cursor_byte, &clean);
        self.cursor_byte += clean.len();
        self.normalize_cursor();
        self.preferred_column = None;
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn previous(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .take_while(|byte| *byte < self.cursor_byte)
            .last()
            .unwrap_or(0)
    }

    pub(super) fn next(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .find(|byte| *byte > self.cursor_byte)
            .unwrap_or(self.text.len())
    }

    pub(super) fn rows(&self, width: usize) -> Vec<InputRow> {
        let width = width.max(1);
        let mut rows = Vec::new();
        let (mut start, mut columns) = (0, 0);
        for (byte, ch) in self.text.grapheme_indices(true) {
            if ch == "\n" {
                rows.push(InputRow { start, end: byte });
                start = byte + 1;
                columns = 0;
                continue;
            }
            let size = ch.width();
            if columns > 0 && columns + size > width {
                rows.push(InputRow { start, end: byte });
                start = byte;
                columns = 0;
            }
            columns += size;
        }
        rows.push(InputRow {
            start,
            end: self.text.len(),
        });
        if columns >= width {
            rows.push(InputRow {
                start: self.text.len(),
                end: self.text.len(),
            });
        }
        rows
    }

    pub(super) fn position(&self, rows: &[InputRow]) -> (usize, usize) {
        let row = rows
            .iter()
            .rposition(|row| row.start <= self.cursor_byte)
            .unwrap_or(0);
        (row, self.text[rows[row].start..self.cursor_byte].width())
    }

    pub(super) fn edit_key(&mut self, key: KeyCode, width: usize) {
        if matches!(key, KeyCode::Backspace | KeyCode::Delete) && self.delete_selection() {
            self.normalize_cursor();
            self.preferred_column = None;
            return;
        }
        if matches!(key, KeyCode::Left | KeyCode::Right) {
            if let Some(range) = self.selection_range() {
                self.cursor_byte = if key == KeyCode::Left {
                    range.start
                } else {
                    range.end
                };
                self.clear_selection();
                self.preferred_column = None;
                return;
            }
        }
        if matches!(
            key,
            KeyCode::Left
                | KeyCode::Right
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Home
                | KeyCode::End
        ) {
            self.clear_selection();
        }
        if matches!(key, KeyCode::Up | KeyCode::Down) {
            let rows = self.rows(width);
            let (row, column) = self.position(&rows);
            let desired = *self.preferred_column.get_or_insert(column);
            let target = if key == KeyCode::Up {
                row.saturating_sub(1)
            } else {
                (row + 1).min(rows.len() - 1)
            };
            self.cursor_byte = self.hit_test(width, target, desired);
            // A soft-wrap boundary belongs to the following visual row.
            if rows
                .get(target + 1)
                .is_some_and(|row| row.start == self.cursor_byte)
                && self.cursor_byte > rows[target].start
            {
                self.cursor_byte = self.previous();
            }
            return;
        }
        self.preferred_column = None;
        match key {
            KeyCode::Left => self.cursor_byte = self.previous(),
            KeyCode::Right => self.cursor_byte = self.next(),
            KeyCode::Home => {
                self.cursor_byte = self.text[..self.cursor_byte]
                    .rfind('\n')
                    .map_or(0, |byte| byte + 1)
            }
            KeyCode::End => {
                self.cursor_byte += self.text[self.cursor_byte..]
                    .find('\n')
                    .unwrap_or(self.text.len() - self.cursor_byte)
            }
            KeyCode::Backspace => {
                let previous = self.previous();
                self.text.drain(previous..self.cursor_byte);
                self.cursor_byte = previous;
            }
            KeyCode::Delete => {
                self.text.drain(self.cursor_byte..self.next());
            }
            _ => {}
        }
        self.normalize_cursor();
    }
}

#[derive(Clone, Copy)]
pub(super) enum SelectionUnit {
    Grapheme,
    Word,
    Line,
}

pub(super) struct Selection {
    anchor: Range<usize>,
    range: Range<usize>,
    unit: SelectionUnit,
}

impl InputEditor {
    // Editing can join formerly separate graphemes across the edit boundary.
    fn normalize_cursor(&mut self) {
        self.cursor_byte = self
            .text
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .find(|byte| *byte >= self.cursor_byte)
            .unwrap_or(self.text.len());
    }

    fn boundary(&self, byte: usize) -> usize {
        let byte = byte.min(self.text.len());
        if byte == self.text.len() {
            return byte;
        }
        self.text
            .grapheme_indices(true)
            .map(|(offset, _)| offset)
            .take_while(|offset| *offset <= byte)
            .last()
            .unwrap_or(0)
    }

    pub(super) fn selection_range(&self) -> Option<Range<usize>> {
        self.selection
            .as_ref()
            .map(|selection| selection.range.clone())
            .filter(|range| !range.is_empty())
    }

    #[cfg(test)]
    pub(super) fn selected_text(&self) -> Option<String> {
        self.selection_range()
            .map(|range| self.text[range].to_owned())
    }

    pub(super) fn clear_selection(&mut self) {
        self.selection = None;
    }

    pub(super) fn clear_selection_if(&mut self, text: &str, range: &Range<usize>) -> bool {
        if self.text == text && self.selection_range().as_ref() == Some(range) {
            self.clear_selection();
            true
        } else {
            false
        }
    }

    fn unit_range(&self, byte: usize, unit: SelectionUnit) -> Range<usize> {
        match unit {
            SelectionUnit::Grapheme => byte..byte,
            SelectionUnit::Word => self
                .text
                .split_word_bound_indices()
                .find(|(start, word)| *start <= byte && byte < start + word.len())
                .map(|(start, word)| start..start + word.len())
                .unwrap_or(byte..byte),
            SelectionUnit::Line => {
                let start = self.text[..byte].rfind('\n').map_or(0, |index| index + 1);
                let end = self.text[byte..]
                    .find('\n')
                    .map_or(self.text.len(), |index| byte + index + 1);
                start..end
            }
        }
    }

    pub(super) fn begin_selection(&mut self, byte: usize, clicks: u8) {
        let byte = self.boundary(byte);
        let unit = match clicks {
            2 => SelectionUnit::Word,
            3.. => SelectionUnit::Line,
            _ => SelectionUnit::Grapheme,
        };
        let range = self.unit_range(byte, unit);
        self.cursor_byte = range.end;
        self.preferred_column = None;
        self.selection = Some(Selection {
            anchor: range.clone(),
            range,
            unit,
        });
    }

    pub(super) fn extend_selection(&mut self, byte: usize) {
        let byte = self.boundary(byte);
        let Some(selection) = self.selection.as_ref() else {
            return;
        };
        let target = self.unit_range(byte, selection.unit);
        let anchor = selection.anchor.clone();
        let range = if byte < anchor.start {
            target.start..anchor.end
        } else {
            anchor.start..target.end.max(anchor.end)
        };
        self.cursor_byte = if byte < anchor.start {
            range.start
        } else {
            range.end
        };
        self.selection.as_mut().unwrap().range = range;
        self.preferred_column = None;
    }

    fn delete_selection(&mut self) -> bool {
        let range = self.selection_range();
        self.clear_selection();
        if let Some(range) = range {
            self.cursor_byte = range.start;
            self.text.replace_range(range, "");
            true
        } else {
            false
        }
    }

    pub(super) fn hit_test(&self, width: usize, visual_row: usize, column: usize) -> usize {
        let rows = self.rows(width);
        let row = &rows[visual_row.min(rows.len() - 1)];
        let mut columns = 0;
        for (offset, grapheme) in self.text[row.start..row.end].grapheme_indices(true) {
            let end_column = columns + grapheme.width();
            if column < end_column {
                return row.start + offset;
            }
            columns = end_column;
        }
        row.end
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_deletion_and_wrapping_preserve_graphemes() {
        let mut editor = InputEditor::from("a👩‍💻e\u{301}中".to_owned());
        editor.edit_key(KeyCode::Left, 4);
        assert_eq!(&editor.text[editor.cursor_byte..], "中");
        editor.edit_key(KeyCode::Backspace, 4);
        assert_eq!(editor.text, "a👩‍💻中");
        editor.edit_key(KeyCode::Left, 4);
        assert_eq!(editor.cursor_byte, 1);
        editor.edit_key(KeyCode::Delete, 4);
        assert_eq!(editor.text, "a中");
        let editor = InputEditor::from("👩‍💻e\u{301}中".to_owned());
        let rows = editor.rows(2);
        assert_eq!(&editor.text[rows[0].start..rows[0].end], "👩‍💻");
        assert_eq!(&editor.text[rows[1].start..rows[1].end], "e\u{301}");
        assert_eq!(editor.hit_test(2, 0, 1), 0);
        assert_eq!(editor.hit_test(2, 1, 1), "👩‍💻e\u{301}".len());
    }

    #[test]
    fn inserted_joiner_does_not_leave_cursor_inside_a_grapheme() {
        let mut editor = InputEditor::from("\u{1f469}\u{1f4bb}".to_owned());
        editor.cursor_byte = "\u{1f469}".len();
        editor.insert("\u{200d}");
        assert_eq!(editor.cursor_byte, editor.text.len());
        editor.edit_key(KeyCode::Backspace, 10);
        assert!(editor.text.is_empty());
    }

    #[test]
    fn deleting_a_separator_keeps_cursor_on_a_grapheme_boundary() {
        let mut editor = InputEditor::from("e\n\u{301}x".to_owned());
        editor.cursor_byte = 1;
        editor.edit_key(KeyCode::Delete, 10);
        assert_eq!(editor.text, "e\u{301}x");
        assert_eq!(editor.cursor_byte, "e\u{301}".len());
        editor.edit_key(KeyCode::Backspace, 10);
        assert_eq!(editor.text, "x");
    }

    #[test]
    fn reverse_drag_replacement_and_collapse_use_byte_ranges() {
        let mut editor = InputEditor::from("a中👩‍💻z".to_owned());
        let end = editor.text.len() - 1;
        editor.begin_selection(end, 1);
        editor.extend_selection(1);
        assert_eq!(editor.selected_text().as_deref(), Some("中👩‍💻"));
        editor.edit_key(KeyCode::Left, 20);
        assert_eq!(editor.cursor_byte, 1);
        assert!(editor.selection_range().is_none());
        editor.begin_selection(1, 1);
        editor.extend_selection(end);
        editor.edit_key(KeyCode::Right, 20);
        assert_eq!(editor.cursor_byte, end);
        editor.begin_selection(end, 1);
        editor.extend_selection(1);
        editor.insert("x\r\ny");
        assert_eq!(editor.text, "ax\nyz");
        editor.begin_selection(1, 1);
        editor.extend_selection(4);
        editor.edit_key(KeyCode::Delete, 20);
        assert_eq!(editor.text, "az");
    }

    #[test]
    fn word_and_line_drag_preserve_anchor_unit() {
        let mut editor = InputEditor::from("alpha βeta omega\nnext".to_owned());
        editor.begin_selection(8, 2);
        assert_eq!(editor.selected_text().as_deref(), Some("βeta"));
        editor.extend_selection(1);
        assert_eq!(editor.selected_text().as_deref(), Some("alpha βeta"));
        editor.extend_selection(13);
        assert_eq!(editor.selected_text().as_deref(), Some("βeta omega"));
        editor.begin_selection(8, 3);
        assert_eq!(
            editor.selected_text().as_deref(),
            Some("alpha βeta omega\n")
        );
        editor.extend_selection(editor.text.len());
        assert_eq!(
            editor.selected_text().as_deref(),
            Some(editor.text.as_str())
        );
    }

    #[test]
    fn stale_copy_cannot_clear_changed_selection_or_text() {
        let mut editor = InputEditor::from("one two".to_owned());
        editor.begin_selection(0, 2);
        let text = editor.text.clone();
        let range = editor.selection_range().unwrap();
        editor.begin_selection(4, 2);
        assert!(!editor.clear_selection_if(&text, &range));
        let range = editor.selection_range().unwrap();
        assert!(!editor.clear_selection_if("different", &range));
        assert!(editor.clear_selection_if(&text, &range));
    }

    #[test]
    fn visual_hit_testing_handles_blank_rows_and_wide_cells() {
        let editor = InputEditor::from("中a\n\nxyz".to_owned());
        assert_eq!(editor.hit_test(3, 0, 0), 0);
        assert_eq!(editor.hit_test(3, 0, 1), 0);
        assert_eq!(editor.hit_test(3, 0, 2), 3);
        assert_eq!(editor.hit_test(3, 1, 20), 5);
        assert_eq!(editor.hit_test(3, 2, 2), 8);
        assert_eq!(editor.hit_test(3, 100, 100), editor.text.len());
    }
}
