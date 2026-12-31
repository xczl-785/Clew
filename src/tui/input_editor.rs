use clew::{skills::SkillSelection, user_image::PreparedUserImage};
use crossterm::event::KeyCode;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Default)]
pub(super) struct InputEditor {
    pub(super) text: String,
    pub(super) cursor_byte: usize,
    pub(super) preferred_column: Option<usize>,
    pub(super) viewport_row: usize,
    pub(super) selection: Option<Selection>,
    skill_mentions: Vec<SkillMention>,
    pastes: Vec<PasteBlock>,
}

#[derive(Clone)]
struct SkillMention {
    range: Range<usize>,
    selection: SkillSelection,
}

#[derive(Clone)]
struct PasteBlock {
    range: Range<usize>,
    label: String,
    body: PasteBody,
}

#[derive(Clone)]
enum PasteBody {
    Text(String),
    Image(PreparedUserImage),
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
    pub(super) fn insert_paste(&mut self, text: &str, label: impl FnOnce(usize, usize) -> String) {
        let body = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|ch| *ch == '\n' || *ch == '\t' || !ch.is_control())
            .collect::<String>();
        let lines = body.split('\n').count();
        let chars = body.chars().count();
        if lines < 3 && chars <= 150 {
            self.insert_clean(&body);
            return;
        }
        self.delete_selection();
        self.cursor_byte = self.snap_atomic_boundary(self.cursor_byte);
        let start = self.cursor_byte;
        let label = label(lines, chars);
        self.insert_clean(&label);
        self.pastes.push(PasteBlock {
            range: start..start + label.len(),
            label,
            body: PasteBody::Text(body),
        });
        self.pastes.sort_by_key(|paste| paste.range.start);
    }

    pub(super) fn insert_image(&mut self, image: PreparedUserImage, label: String) {
        // Adding an attachment is not replacement text. Preserve any selected body.
        self.clear_selection();
        self.cursor_byte = self.snap_atomic_boundary(self.cursor_byte);
        let start = self.cursor_byte;
        self.insert_clean(&label);
        self.pastes.push(PasteBlock {
            range: start..start + label.len(),
            label,
            body: PasteBody::Image(image),
        });
        self.pastes.sort_by_key(|paste| paste.range.start);
    }

    pub(super) fn has_images(&self) -> bool {
        self.pastes
            .iter()
            .any(|paste| matches!(paste.body, PasteBody::Image(_)) && self.valid_paste(paste))
    }

    pub(super) fn images(&self) -> Vec<PreparedUserImage> {
        self.pastes
            .iter()
            .filter(|paste| self.valid_paste(paste))
            .filter_map(|paste| match &paste.body {
                PasteBody::Text(_) => None,
                PasteBody::Image(image) => Some(image.clone()),
            })
            .collect()
    }

    pub(super) fn clear_for_local_command(&mut self) {
        let mut draft = Self::default();
        for paste in self.pastes.iter().filter(|paste| self.valid_paste(paste)) {
            if let PasteBody::Image(image) = &paste.body {
                draft.insert_image(image.clone(), paste.label.clone());
            }
        }
        *self = draft;
    }

    pub(super) fn expanded_text(&self) -> String {
        self.expanded_range(0..self.text.len())
    }

    pub(super) fn expanded_range(&self, range: Range<usize>) -> String {
        let range = self.expand_atomic_range(range);
        let mut result = String::new();
        let mut offset = range.start;
        for paste in self.pastes.iter().filter(|paste| {
            self.valid_paste(paste)
                && range.start <= paste.range.start
                && paste.range.end <= range.end
        }) {
            result.push_str(&self.text[offset..paste.range.start]);
            if let PasteBody::Text(body) = &paste.body {
                result.push_str(body);
            }
            offset = paste.range.end;
        }
        result.push_str(&self.text[offset..range.end]);
        result
    }

    pub(super) fn paste_ranges(&self) -> Vec<Range<usize>> {
        self.pastes
            .iter()
            .filter(|paste| self.valid_paste(paste))
            .map(|paste| paste.range.clone())
            .collect()
    }

    pub(super) fn has_pastes(&self) -> bool {
        self.pastes
            .iter()
            .any(|paste| matches!(paste.body, PasteBody::Text(_)) && self.valid_paste(paste))
    }

    pub(super) fn expand_paste_at(&mut self, byte: usize) -> bool {
        let Some(paste) = self
            .pastes
            .iter()
            .find(|paste| self.valid_paste(paste) && paste.range.contains(&byte))
            .cloned()
        else {
            return false;
        };
        let PasteBody::Text(body) = paste.body else {
            return false;
        };
        self.replace(paste.range.clone(), &body);
        self.cursor_byte = paste.range.start + body.len();
        self.clear_selection();
        self.preferred_column = None;
        self.normalize_cursor();
        true
    }

    pub(super) fn expand_paste_at_cursor(&mut self) -> bool {
        let byte = self
            .paste_ranges()
            .iter()
            .find(|range| range.end == self.cursor_byte)
            .map_or(self.cursor_byte, |range| range.start);
        self.expand_paste_at(byte)
    }

    fn valid_paste(&self, paste: &PasteBlock) -> bool {
        self.text.get(paste.range.clone()) == Some(paste.label.as_str())
    }

    fn atomic_ranges(&self) -> Vec<Range<usize>> {
        let mut ranges = self.mention_ranges();
        ranges.extend(self.paste_ranges());
        ranges.sort_by_key(|range| range.start);
        ranges
    }

    pub(super) fn insert_skill(&mut self, range: Range<usize>, selection: SkillSelection) {
        let range = self.expand_atomic_range(range);
        let token = format!("${}", selection.name);
        let start = range.start;
        self.replace(range, &token);
        self.skill_mentions.push(SkillMention {
            range: start..start + token.len(),
            selection,
        });
        self.skill_mentions
            .sort_by_key(|mention| mention.range.start);
        self.cursor_byte = start + token.len();
        self.clear_selection();
        self.preferred_column = None;
    }

    pub(super) fn insert_file_path(&mut self, range: Range<usize>, path: &str) {
        let start = range.start;
        let mut inserted = String::new();
        if self.text[..start]
            .chars()
            .next_back()
            .is_some_and(|ch| !ch.is_whitespace())
        {
            inserted.push(' ');
        }
        if path.chars().any(char::is_whitespace) && !path.contains('"') {
            inserted.push('"');
            inserted.push_str(path);
            inserted.push('"');
        } else {
            inserted.push_str(path);
        }
        // Keep the original suffix separator after the cursor, so continued
        // typing cannot join the selected path or the existing following word.
        inserted.push(' ');
        self.replace(range, &inserted);
        self.cursor_byte = start + inserted.len();
        self.clear_selection();
        self.preferred_column = None;
    }

    pub(super) fn skill_selections(&self) -> Vec<SkillSelection> {
        self.skill_mentions
            .iter()
            .filter(|mention| self.valid_mention(mention))
            .map(|mention| mention.selection.clone())
            .collect()
    }

    pub(super) fn mention_ranges(&self) -> Vec<Range<usize>> {
        self.skill_mentions
            .iter()
            .filter(|mention| self.valid_mention(mention))
            .map(|mention| mention.range.clone())
            .collect()
    }

    pub(super) fn is_skill_range(&self, range: &Range<usize>) -> bool {
        self.mention_ranges().iter().any(|mention| {
            if range.is_empty() {
                mention.start < range.start && range.start < mention.end
            } else {
                mention.start < range.end && range.start < mention.end
            }
        })
    }

    pub(super) fn restore_skills(&mut self, selections: &[SkillSelection]) {
        self.skill_mentions.clear();
        for selection in selections {
            let token = format!("${}", selection.name);
            let existing = self.available_skill_token(&token);
            let range = existing.unwrap_or_else(|| {
                if !self.text.is_empty() && !self.text.ends_with(char::is_whitespace) {
                    self.text.push(' ');
                }
                let start = self.text.len();
                self.text.push_str(&token);
                start..self.text.len()
            });
            self.skill_mentions.push(SkillMention {
                range,
                selection: selection.clone(),
            });
        }
        self.skill_mentions
            .sort_by_key(|mention| mention.range.start);
        self.cursor_byte = self.text.len();
        self.clear_selection();
        self.preferred_column = None;
    }

    // The stored text is already the last sent input. Bind the original
    // identities to existing tokens instead of changing that text on entry.
    pub(super) fn bind_existing_skills(
        &mut self,
        selections: Vec<SkillSelection>,
    ) -> Vec<SkillSelection> {
        let mut detached = Vec::new();
        for selection in selections {
            let token = format!("${}", selection.name);
            if let Some(range) = self.available_skill_token(&token) {
                self.skill_mentions.push(SkillMention { range, selection });
            } else {
                detached.push(selection);
            }
        }
        self.skill_mentions
            .sort_by_key(|mention| mention.range.start);
        detached
    }

    fn available_skill_token(&self, token: &str) -> Option<Range<usize>> {
        self.text.match_indices(token).find_map(|(start, _)| {
            let range = start..start + token.len();
            let terminated = self.text[range.end..]
                .chars()
                .next()
                .is_none_or(|ch| !ch.is_alphanumeric() && ch != '_' && ch != '-');
            (terminated && !self.is_skill_range(&range)).then_some(range)
        })
    }

    #[cfg(test)]
    pub(super) fn prepend_draft(&mut self, text: &str, selections: &[SkillSelection]) {
        let mut recovered = Self::from(text.to_owned());
        recovered.restore_skills(selections);
        self.prepend_editor(recovered);
    }

    pub(super) fn prepend_editor(&mut self, mut recovered: Self) {
        if !recovered.text.is_empty() && !self.text.is_empty() {
            recovered.text.push('\n');
        }
        self.replace(0..0, &recovered.text);
        self.skill_mentions.extend(recovered.skill_mentions);
        self.pastes.extend(recovered.pastes);
        self.pastes.sort_by_key(|paste| paste.range.start);
        self.skill_mentions
            .sort_by_key(|mention| mention.range.start);
        self.cursor_byte = self.text.len();
        self.clear_selection();
        self.preferred_column = None;
    }

    pub(super) fn clear_skill_mentions(&mut self) {
        for range in self.mention_ranges().into_iter().rev() {
            if self.cursor_byte >= range.end {
                self.cursor_byte -= range.len();
            } else if self.cursor_byte > range.start {
                self.cursor_byte = range.start;
            }
            self.replace(range, "");
        }
        self.skill_mentions.clear();
        self.clear_selection();
        self.normalize_cursor();
        self.preferred_column = None;
    }

    fn valid_mention(&self, mention: &SkillMention) -> bool {
        self.text
            .get(mention.range.clone())
            .is_some_and(|text| text.strip_prefix('$') == Some(mention.selection.name.as_str()))
    }

    fn snap_atomic_boundary(&self, byte: usize) -> usize {
        self.atomic_ranges()
            .into_iter()
            .find(|range| range.start < byte && byte < range.end)
            .map_or(byte, |range| {
                if byte - range.start < range.end - byte {
                    range.start
                } else {
                    range.end
                }
            })
    }

    fn expand_atomic_range(&self, range: Range<usize>) -> Range<usize> {
        if range.is_empty() {
            let byte = self.snap_atomic_boundary(self.boundary(range.start));
            return byte..byte;
        }
        let mut expanded = self.boundary(range.start)..self.boundary(range.end);
        for mention in self.atomic_ranges() {
            if mention.start < expanded.end && expanded.start < mention.end {
                expanded.start = expanded.start.min(mention.start);
                expanded.end = expanded.end.max(mention.end);
            }
        }
        expanded
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        let valid: Vec<_> = self.mention_ranges();
        self.skill_mentions.retain_mut(|mention| {
            if !valid.contains(&mention.range) {
                return false;
            }
            if mention.range.end <= range.start {
                return true;
            }
            if mention.range.start >= range.end {
                let shift = text.len() as isize - range.len() as isize;
                mention.range.start = mention.range.start.checked_add_signed(shift).unwrap();
                mention.range.end = mention.range.end.checked_add_signed(shift).unwrap();
                return true;
            }
            false
        });
        let valid_pastes = self.paste_ranges();
        self.pastes.retain_mut(|paste| {
            if !valid_pastes.contains(&paste.range) {
                return false;
            }
            if paste.range.end <= range.start {
                return true;
            }
            if paste.range.start >= range.end {
                let shift = text.len() as isize - range.len() as isize;
                paste.range.start = paste.range.start.checked_add_signed(shift).unwrap();
                paste.range.end = paste.range.end.checked_add_signed(shift).unwrap();
                return true;
            }
            false
        });
        self.text.replace_range(range, text);
    }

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
        self.insert_clean(&clean);
    }

    // Plain source editing, unlike composer insertion, keeps tabs literal.
    pub(super) fn insert_source(&mut self, source: &str) {
        let clean = source
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|ch| *ch == '\n' || *ch == '\t' || !ch.is_control())
            .collect::<String>();
        self.insert_clean(&clean);
    }

    fn insert_clean(&mut self, clean: &str) {
        self.delete_selection();
        self.cursor_byte = self.snap_atomic_boundary(self.cursor_byte);
        self.replace(self.cursor_byte..self.cursor_byte, clean);
        self.cursor_byte += clean.len();
        self.normalize_cursor();
        self.preferred_column = None;
    }

    pub(super) fn retract_paste_burst(&mut self, start: usize) -> bool {
        let range = start..self.cursor_byte;
        if start > self.cursor_byte
            || !self.text.is_char_boundary(start)
            || self
                .atomic_ranges()
                .iter()
                .any(|atom| atom.start < range.end && range.start < atom.end)
        {
            return false;
        }
        self.replace(range, "");
        self.cursor_byte = start;
        self.clear_selection();
        self.preferred_column = None;
        true
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn previous(&self) -> usize {
        if let Some(range) = self
            .atomic_ranges()
            .into_iter()
            .find(|range| range.start < self.cursor_byte && self.cursor_byte <= range.end)
        {
            return range.start;
        }
        let byte = self
            .text
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .take_while(|byte| *byte < self.cursor_byte)
            .last()
            .unwrap_or(0);
        self.atomic_ranges()
            .into_iter()
            .find(|range| range.start < byte && byte < range.end)
            .map_or(byte, |range| range.start)
    }

    pub(super) fn next(&self) -> usize {
        if let Some(range) = self
            .atomic_ranges()
            .into_iter()
            .find(|range| range.start <= self.cursor_byte && self.cursor_byte < range.end)
        {
            return range.end;
        }
        let byte = self
            .text
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .find(|byte| *byte > self.cursor_byte)
            .unwrap_or(self.text.len());
        self.atomic_ranges()
            .into_iter()
            .find(|range| range.start < byte && byte < range.end)
            .map_or(byte, |range| range.end)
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
            let size = if ch == "\t" { 4 } else { ch.width() };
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
        (
            row,
            self.text[rows[row].start..self.cursor_byte]
                .replace('\t', "    ")
                .width(),
        )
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
                let range = self.expand_atomic_range(self.previous()..self.cursor_byte);
                self.cursor_byte = range.start;
                self.replace(range, "");
            }
            KeyCode::Delete => {
                let range = self.expand_atomic_range(self.cursor_byte..self.next());
                self.cursor_byte = range.start;
                self.replace(range, "");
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

#[derive(Clone)]
pub(super) struct Selection {
    anchor: Range<usize>,
    range: Range<usize>,
    unit: SelectionUnit,
}

impl InputEditor {
    // Editing can join formerly separate graphemes across the edit boundary.
    fn normalize_cursor(&mut self) {
        if self
            .atomic_ranges()
            .iter()
            .any(|range| range.start == self.cursor_byte || range.end == self.cursor_byte)
        {
            return;
        }
        self.cursor_byte = self
            .text
            .grapheme_indices(true)
            .map(|(byte, _)| byte)
            .find(|byte| *byte >= self.cursor_byte)
            .unwrap_or(self.text.len());
        self.cursor_byte = self.snap_atomic_boundary(self.cursor_byte);
    }

    fn boundary(&self, byte: usize) -> usize {
        let byte = byte.min(self.text.len());
        if self
            .atomic_ranges()
            .iter()
            .any(|range| range.start == byte || range.end == byte)
        {
            return byte;
        }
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
            .map(|range| self.expanded_range(range))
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
        if matches!(unit, SelectionUnit::Word)
            && let Some(range) = self
                .atomic_ranges()
                .into_iter()
                .find(|range| range.contains(&byte))
        {
            return range;
        }
        self.expand_atomic_range(match unit {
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
        })
    }

    pub(super) fn begin_selection(&mut self, byte: usize, clicks: u8) {
        let byte = if clicks == 1 {
            self.snap_atomic_boundary(self.boundary(byte))
        } else {
            self.boundary(byte)
        };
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
        let byte = self.snap_atomic_boundary(self.boundary(byte));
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
            let range = self.expand_atomic_range(range);
            self.cursor_byte = range.start;
            self.replace(range, "");
            true
        } else {
            false
        }
    }

    pub(super) fn hit_test(&self, width: usize, visual_row: usize, column: usize) -> usize {
        self.snap_atomic_boundary(self.hit_test_raw(width, visual_row, column))
    }

    pub(super) fn hit_test_raw(&self, width: usize, visual_row: usize, column: usize) -> usize {
        let rows = self.rows(width);
        let row = &rows[visual_row.min(rows.len() - 1)];
        let mut columns = 0;
        for (offset, grapheme) in self.text[row.start..row.end].grapheme_indices(true) {
            let end_column = columns
                + if grapheme == "\t" {
                    4
                } else {
                    grapheme.width()
                };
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
    fn file_completion_quotes_spaces_and_preserves_following_text() {
        let mut editor = InputEditor::from("请看 @sr next".to_owned());
        let start = editor.text.find('@').unwrap();
        editor.insert_file_path(start..start + 3, "src/中文 文件.rs");
        assert_eq!(editor.text, "请看 \"src/中文 文件.rs\"  next");
        editor.insert("more");
        assert_eq!(editor.text, "请看 \"src/中文 文件.rs\" more next");
        assert!(editor.skill_selections().is_empty());
    }

    #[test]
    fn file_completion_keeps_paste_payload_and_separates_line_break() {
        let mut editor = InputEditor::default();
        editor.insert_paste("one\ntwo\nthree", paste_label);
        editor.insert(" @sr\nnext");
        let start = editor.text.find('@').unwrap();
        editor.insert_file_path(start..start + 3, "src/main.rs");
        assert_eq!(editor.expanded_text(), "one\ntwo\nthree src/main.rs \nnext");
        assert_eq!(editor.paste_ranges().len(), 1);
    }

    #[test]
    fn file_completion_preserves_an_existing_skill_identity() {
        let choice = skill("review", "/packages/review/SKILL.md");
        let mut editor = InputEditor::from("@sr ".to_owned());
        editor.insert_skill(editor.text.len()..editor.text.len(), choice.clone());
        editor.insert_file_path(0..3, "src/main.rs");
        assert_eq!(editor.skill_selections(), vec![choice]);
        assert_eq!(editor.expanded_text(), "src/main.rs  $review");
    }

    fn paste_label(lines: usize, chars: usize) -> String {
        format!("[粘贴 {lines} 行 · {chars} 字符]")
    }

    #[test]
    fn paste_fold_threshold_uses_logical_lines_and_unicode_characters() {
        for (text, folded) in [
            ("中".repeat(150), false),
            ("中".repeat(151), true),
            ("a\nb".into(), false),
            ("a\nb\n".into(), true),
        ] {
            let mut editor = InputEditor::default();
            editor.insert_paste(&text, paste_label);
            assert_eq!(editor.expanded_text(), text);
            assert_eq!(editor.text != text, folded);
        }
    }

    #[test]
    fn folded_pastes_move_select_copy_and_delete_atomically() {
        let mut editor = InputEditor::from("前".to_owned());
        let body = "一\n\t二\n三";
        editor.insert_paste(body, paste_label);
        let range = editor.paste_ranges()[0].clone();
        editor.insert("后");
        editor.cursor_byte = range.end;
        editor.edit_key(KeyCode::Left, 80);
        assert_eq!(editor.cursor_byte, range.start);
        editor.edit_key(KeyCode::Right, 80);
        assert_eq!(editor.cursor_byte, range.end);
        editor.begin_selection(range.start + 1, 2);
        assert_eq!(editor.selection_range(), Some(range.clone()));
        assert_eq!(editor.selected_text().as_deref(), Some(body));
        assert_eq!(editor.expanded_range(range.clone()), body);
        assert!(!editor.retract_paste_burst(0));
        editor.edit_key(KeyCode::Delete, 80);
        assert_eq!(editor.text, "前后");
        assert!(!editor.has_pastes());
    }

    #[test]
    fn same_paste_twice_expands_independently_and_preserves_tabs() {
        let mut editor = InputEditor::default();
        let body = "\t一\n\t二\n\t三";
        editor.insert_paste(body, paste_label);
        editor.insert("+");
        editor.insert_paste(body, paste_label);
        let second = editor.paste_ranges()[1].clone();
        assert!(editor.expand_paste_at(second.start + 1));
        assert_eq!(editor.paste_ranges().len(), 1);
        assert!(editor.text.ends_with(body));
        assert_eq!(editor.expanded_text(), format!("{body}+{body}"));
        editor.cursor_byte = editor.paste_ranges()[0].end;
        assert!(editor.expand_paste_at_cursor());
        assert!(!editor.has_pastes());
        assert_eq!(editor.text, format!("{body}+{body}"));
        editor.edit_key(KeyCode::Left, 80);
        assert!(
            !editor.has_pastes(),
            "ordinary edits do not refold expanded text"
        );
        let tab = InputEditor::from("\t中".to_owned());
        assert_eq!(tab.position(&tab.rows(80)), (0, 6));
        assert_eq!(tab.hit_test_raw(80, 0, 3), 0);
        assert_eq!(tab.hit_test_raw(80, 0, 4), 1);
    }

    #[test]
    fn paste_clone_prepend_and_skill_edits_preserve_payloads_and_bindings() {
        let mut first = InputEditor::default();
        first.insert_skill(0..0, skill("audit", "a/SKILL.md"));
        first.insert_paste("a\nb\nc", paste_label);
        let mut editor = InputEditor::default();
        editor.insert_paste("x\ny\nz", paste_label);
        editor.prepend_editor(first.clone());
        assert_eq!(editor.expanded_text(), "$audita\nb\nc\nx\ny\nz");
        assert_eq!(editor.paste_ranges().len(), 2);
        editor.clear_skill_mentions();
        assert_eq!(editor.expanded_text(), "a\nb\nc\nx\ny\nz");
        assert_eq!(first.expanded_text(), "$audita\nb\nc");
        let start = editor.paste_ranges()[0].start;
        editor.cursor_byte = start;
        editor.insert("中");
        assert_eq!(editor.expanded_text(), "中a\nb\nc\nx\ny\nz");
        assert_eq!(editor.paste_ranges()[0].start, "中".len());
        let range = editor.paste_ranges()[0].clone();
        editor.begin_selection(range.start, 1);
        editor.extend_selection(range.end);
        editor.insert("replacement");
        assert_eq!(editor.expanded_text(), "中replacement\nx\ny\nz");
    }

    #[test]
    fn normal_insertion_never_folds_and_raw_hit_preserves_block_identity() {
        let mut editor = InputEditor::default();
        editor.insert("a\nb\nc");
        assert!(!editor.has_pastes());
        editor.clear();
        editor.insert_paste("a\nb\nc", paste_label);
        let range = editor.paste_ranges()[0].clone();
        let width = editor.text.width();
        let raw = editor.hit_test_raw(80, 0, width - 1);
        assert!(range.contains(&raw));
        assert_eq!(editor.hit_test(80, 0, width - 1), range.end);
        assert!(editor.expand_paste_at(raw));
        assert_eq!(editor.text, "a\nb\nc");
    }

    fn skill(name: &str, path: &str) -> clew::skills::SkillSelection {
        clew::skills::SkillSelection {
            id: path.into(),
            name: name.to_owned(),
            description: String::new(),
            allow_implicit_invocation: false,
        }
    }

    #[test]
    fn skill_mentions_move_and_delete_as_whole_units() {
        let mut editor = InputEditor::default();
        editor.insert_skill(0..0, skill("audit", "a/SKILL.md"));
        editor.edit_key(KeyCode::Left, 20);
        assert_eq!(editor.cursor_byte, 0);
        editor.edit_key(KeyCode::Right, 20);
        assert_eq!(editor.cursor_byte, 6);
        editor.edit_key(KeyCode::Backspace, 20);
        assert!(editor.text.is_empty());
        assert!(editor.skill_selections().is_empty());
        editor.insert_skill(0..0, skill("audit", "a/SKILL.md"));
        editor.cursor_byte = 0;
        editor.edit_key(KeyCode::Delete, 20);
        assert!(editor.text.is_empty());
        assert!(editor.skill_selections().is_empty());
    }

    #[test]
    fn unicode_edits_shift_mentions_and_selection_replacement_removes_identity() {
        let mut editor = InputEditor::from("中🙂".to_owned());
        editor.insert_skill(3..3, skill("audit", "a/SKILL.md"));
        editor.cursor_byte = 0;
        editor.insert("👩‍💻");
        let start = "👩‍💻中".len();
        assert_eq!(editor.mention_ranges(), vec![start..start + 6]);
        assert_eq!(editor.hit_test(40, 0, 6), start);
        editor.begin_selection(start + 2, 2);
        editor.insert("替换");
        assert_eq!(editor.text, "👩‍💻中替换🙂");
        assert!(editor.skill_selections().is_empty());
    }

    #[test]
    fn restoring_same_named_skills_preserves_distinct_identities_and_appends_missing() {
        let first = skill("audit", "a/SKILL.md");
        let second = skill("audit", "b/SKILL.md");
        let mut editor = InputEditor::from("中 $audit 后".to_owned());
        editor.restore_skills(&[first.clone(), second.clone()]);
        assert_eq!(editor.text, "中 $audit 后 $audit");
        assert_eq!(
            editor.skill_selections(),
            vec![first.clone(), second.clone()]
        );
        let ranges = editor.mention_ranges();
        editor.cursor_byte = ranges[0].start;
        editor.edit_key(KeyCode::Delete, 40);
        assert_eq!(editor.skill_selections(), vec![second]);
        editor.clear();
        assert!(editor.skill_selections().is_empty());
    }

    #[test]
    fn prepending_and_clearing_preserve_distinct_bindings_and_plain_text() {
        let first = skill("audit", "a/SKILL.md");
        let second = skill("audit", "b/SKILL.md");
        let mut editor = InputEditor::from("draft ".to_owned());
        editor.insert_skill(6..6, second.clone());
        editor.prepend_draft("$audit queued", &[first.clone()]);
        assert_eq!(editor.text, "$audit queued\ndraft $audit");
        assert_eq!(editor.skill_selections(), vec![first, second]);
        editor.clear_skill_mentions();
        assert_eq!(editor.text, " queued\ndraft ");
        assert_eq!(editor.cursor_byte, editor.text.len());
        assert!(editor.skill_selections().is_empty());
    }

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
