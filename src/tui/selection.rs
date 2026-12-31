//! UI-only selection and copy routing. Never submits input or mutates runtime facts.
use super::*;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct DisplaySnapshot {
    pub conversation: Conversation,
    pub activity: RunActivity,
    pub active_group: Option<usize>,
    pub active_answer: Option<usize>,
    pub running: bool,
}

#[derive(Default)]
pub(super) struct SelectionState {
    last_click: Option<(Instant, u16, u16, u8)>,
    pointer: Option<MouseEvent>,
    drag: Option<Drag>,
    read: Option<ReadSelection>,
    request: Option<(clipboard::Operation, ClipboardOwner)>,
    pending: Option<(u64, ClipboardOwner)>,
    generation: u64,
    surface: Option<(&'static str, String)>,
}
enum ClipboardOwner {
    Input {
        text: String,
        range: Range<usize>,
        generation: u64,
    },
    Read(u64),
    Paste {
        text: String,
        cursor: usize,
        selection: Option<Range<usize>>,
        generation: u64,
    },
}
enum Drag {
    Input {
        down: (u16, u16),
        moved: bool,
        paste: Option<Range<usize>>,
    },
    Surface(&'static str),
    Conversation {
        down: (u16, u16),
        moved: bool,
        following: bool,
        target: Option<(usize, usize)>,
    },
}
struct ReadSelection {
    origin: Range<usize>,
    end: usize,
    clicks: u8,
}
impl ReadSelection {
    fn range(&self) -> Range<usize> {
        self.origin.start.min(self.end)..self.origin.end.max(self.end)
    }
}

#[derive(Default)]
pub(super) struct CopyDocument {
    pub text: String,
    pub rows: Vec<Vec<(u16, Range<usize>)>>,
    pub bounds: Vec<Range<usize>>,
}
pub(super) struct ReadonlySurface {
    pub(super) id: &'static str,
    area: Rect,
    source: String,
    offset: usize,
    doc: CopyDocument,
}
impl CopyDocument {
    fn plain(source: &str, width: u16) -> Self {
        let mut doc = Self::default();
        for (logical_index, logical) in source.split('\n').enumerate() {
            if logical_index > 0 {
                doc.text.push('\n');
            }
            for visual in wrap_conversation(logical, width) {
                let base = doc.text.len();
                let copy = copy_text::CopyRow::plain(&visual, false);
                doc.text.push_str(&copy.text);
                doc.rows.push(
                    copy.cells
                        .into_iter()
                        .map(|(x, r)| (x, base + r.start..base + r.end))
                        .collect(),
                );
                doc.bounds.push(base..doc.text.len());
            }
        }
        doc
    }
    #[cfg(test)]
    pub fn new(lines: &[ConversationLine]) -> Self {
        let mut doc = Self::default();
        doc.replace_suffix(lines, 0);
        doc
    }

    /// Replace rows from a complete message boundary, preserving the prefix's copy
    /// offsets. The caller must not split a table row's column-major copy group.
    pub fn replace_suffix(&mut self, lines: &[ConversationLine], from_row: usize) {
        debug_assert!(from_row <= self.bounds.len() && from_row <= lines.len());
        let text_end = from_row
            .checked_sub(1)
            .map_or(0, |row| self.bounds[row].end);
        self.text.truncate(text_end);
        self.rows.truncate(from_row);
        self.bounds.truncate(from_row);
        let doc = self;
        doc.rows.resize_with(lines.len(), Vec::new);
        doc.bounds.resize(lines.len(), 0..0);
        let mut index = from_row;
        // An empty but present row still participates in hard line breaks.
        let mut has_text = lines[..from_row].iter().any(|line| line.copy.present);
        while index < lines.len() {
            let row = &lines[index].copy;
            if !row.present {
                doc.bounds[index] = doc.text.len()..doc.text.len();
                index += 1;
                continue;
            }
            if has_text && !row.joined {
                doc.text.push('\n');
            }
            has_text = true;
            if let Some(table) = &row.table {
                let start = index;
                while index < lines.len()
                    && lines[index].position.entry == lines[start].position.entry
                    && lines[index].position.part == lines[start].position.part
                    && lines[index].position.field == lines[start].position.field
                    && lines[index]
                        .copy
                        .table
                        .as_ref()
                        .is_some_and(|t| t.row == table.row)
                {
                    index += 1;
                }
                let base = doc.text.len();
                for col in 0..table.columns.len() {
                    if col > 0 {
                        doc.text.push('\t');
                    }
                    for n in start..index {
                        let copy = &lines[n].copy;
                        let Some(range) = copy.table.as_ref().and_then(|t| t.columns.get(col))
                        else {
                            continue;
                        };
                        let offset = doc.text.len();
                        doc.text.push_str(&copy.text[range.clone()]);
                        for (x, cell) in &copy.cells {
                            if cell.start >= range.start && cell.end <= range.end {
                                doc.rows[n].push((
                                    *x,
                                    offset + cell.start - range.start
                                        ..offset + cell.end - range.start,
                                ));
                            }
                        }
                    }
                }
                for n in start..index {
                    doc.rows[n].sort_by_key(|(x, _)| *x);
                    doc.bounds[n] = base..doc.text.len();
                }
            } else {
                let base = doc.text.len();
                doc.text.push_str(&row.text);
                doc.rows[index] = row
                    .cells
                    .iter()
                    .map(|(x, r)| (*x, base + r.start..base + r.end))
                    .collect();
                doc.bounds[index] = base..doc.text.len();
                index += 1;
            }
        }
    }
    fn hit(&self, row: usize, column: u16) -> usize {
        let row = row.min(self.rows.len().saturating_sub(1));
        let Some(cells) = self.rows.get(row) else {
            return 0;
        };
        for (x, r) in cells {
            let width = self.text[r.clone()].width().max(1) as u16;
            if column < x.saturating_add(width) {
                return r.start;
            }
        }
        cells
            .last()
            .map(|(_, r)| r.end)
            .unwrap_or_else(|| self.bounds.get(row).map_or(0, |r| r.end))
    }
}

fn unit(text: &str, byte: usize, clicks: u8) -> Range<usize> {
    let byte = byte.min(text.len());
    if clicks == 2 {
        return text
            .split_word_bound_indices()
            .find(|(s, w)| *s <= byte && byte < *s + w.len())
            .map(|(s, w)| s..s + w.len())
            .unwrap_or(byte..byte);
    }
    if clicks == 3 {
        return text[..byte].rfind('\n').map_or(0, |n| n + 1)
            ..text[byte..].find('\n').map_or(text.len(), |n| byte + n + 1);
    }
    byte..byte
}
fn copy_key(key: KeyEvent) -> bool {
    key.kind != KeyEventKind::Release
        && ((matches!(key.code, KeyCode::Char('c' | 'C'))
            && key.modifiers.contains(KeyModifiers::CONTROL))
            || (key.code == KeyCode::Insert && key.modifiers == KeyModifiers::CONTROL))
}

impl TuiState {
    pub(super) fn reset_selection_for_view(&mut self) {
        self.finish_paste_burst();
        self.release_reading_selection();
        self.selection = SelectionState::default();
        self.input.clear_selection();
    }

    fn selection_modal(&self) -> bool {
        self.management.is_some()
            || self.sessions.is_some()
            || self.fork_picker.is_some()
            || self.rewind_panel.is_some()
            || self.app_settings.is_some()
            || self.mcp_panel.is_some()
            || self.skill_management_open
    }
    pub(super) fn release_reading_selection(&mut self) {
        self.selection.read = None;
        self.selection.drag = None;
        self.selection.surface = None;
        self.selection.generation = self.selection.generation.wrapping_add(1);
        if self.selection_snapshot.take().is_some() {
            self.conversation_layout.width = 0;
        }
    }
    pub(super) fn has_copy_selection(&self) -> bool {
        if self.collaboration.is_open() && !self.permissions_modal_open() {
            return self.collaboration.has_copy_selection();
        }
        if self.selection_modal() {
            return false;
        }
        (self.models.is_none() && self.input.selection_range().is_some())
            || self
                .selection
                .read
                .as_ref()
                .is_some_and(|s| !s.range().is_empty())
    }
    pub(super) fn selection_copy_key(&mut self, key: KeyEvent) -> bool {
        if copy_key(key) && self.has_copy_selection() {
            self.queue_copy();
            true
        } else {
            false
        }
    }
    fn queue_copy(&mut self) {
        if self.selection.request.is_some() || self.selection.pending.is_some() {
            return;
        }
        let request = if let Some(range) = self.input.selection_range() {
            Some((
                self.input.expanded_range(range.clone()),
                ClipboardOwner::Input {
                    text: self.input.text.clone(),
                    range,
                    generation: self.selection.generation,
                },
            ))
        } else if let Some(read) = &self.selection.read {
            let range = read.range();
            self.selected_document()
                .and_then(|doc| doc.text.get(range))
                .filter(|text| !text.is_empty())
                .map(|text| {
                    (
                        text.to_owned(),
                        ClipboardOwner::Read(self.selection.generation),
                    )
                })
        } else {
            None
        };
        if let Some(request) = request {
            self.selection.drag = None;
            self.selection.request = Some((clipboard::Operation::Write(request.0), request.1));
        }
    }
    pub(super) fn composer_accepts_paste(&self) -> bool {
        !self.collaboration_readonly
            && !self.collaboration.is_open()
            && !self.selection_modal()
            && self.models.is_none()
            && self.composer_is_editable()
    }

    pub(super) fn clipboard_image_label(
        &self,
        image: &clew::user_image::PreparedUserImage,
    ) -> String {
        let image = image.reference();
        self.locale.format(&messages::tui_paste_image(
            u64::from(image.height),
            u64::from(image.width),
        ))
    }

    fn clipboard_model_supports_images(&self) -> bool {
        self.turn_model.as_ref().map_or_else(
            || self.user_images_supported.unwrap_or(true),
            |model| model.snapshot.lock().unwrap().config.supports_user_images(),
        )
    }

    pub(super) fn clipboard_images_ready_to_send(&mut self) -> bool {
        if !self.input.has_images() {
            return true;
        }
        if !self.clipboard_model_supports_images() {
            self.report_input_feedback(ComposerFeedback::Submission(
                messages::tui_paste_image_model().into(),
            ));
            return false;
        }
        let images = self.input.images();
        if !Self::clipboard_image_budget(&images) {
            self.report_input_feedback(ComposerFeedback::Submission(
                messages::tui_paste_image_limit().into(),
            ));
            return false;
        }
        true
    }

    fn clipboard_image_budget(images: &[clew::user_image::PreparedUserImage]) -> bool {
        images.len() <= clew::user_image::MAX_IMAGES_PER_INPUT
            && images
                .iter()
                .map(|image| image.bytes().len())
                .sum::<usize>()
                <= clew::user_image::MAX_INPUT_IMAGE_BYTES
    }

    fn paste_clipboard_image(&mut self, image: clew::user_image::PreparedUserImage) {
        let reason = if self.edit_input.is_some() {
            Some(messages::tui_paste_image_edit().into())
        } else if !self.clipboard_model_supports_images() {
            Some(messages::tui_paste_image_model().into())
        } else {
            let mut all = self.input.images();
            all.push(image.clone());
            (!Self::clipboard_image_budget(&all)).then(|| messages::tui_paste_image_limit().into())
        };
        if let Some(reason) = reason {
            self.report_input_feedback(ComposerFeedback::Submission(reason));
            return;
        }
        let label = self.clipboard_image_label(&image);
        self.input.insert_image(image, label);
        self.reset_slash_completion();
    }

    fn queue_paste(&mut self) {
        if !self.composer_accepts_paste()
            || self.input_body.width == 0
            || self.selection.request.is_some()
            || self.selection.pending.is_some()
        {
            return;
        }
        self.release_reading_selection();
        self.selection.request = Some((
            clipboard::Operation::Read,
            ClipboardOwner::Paste {
                text: self.input.text.clone(),
                cursor: self.input.cursor_byte,
                selection: self.input.selection_range(),
                generation: self.selection.generation,
            },
        ));
    }

    pub(super) fn service_clipboard(&mut self, worker: &mut clipboard::ClipboardWorker) -> bool {
        if !self.clipboard_owned() {
            if let Some(changed) = self.collaboration.service_clipboard(worker) {
                return changed;
            }
        }
        let mut changed = false;
        if let Some((id, result)) = worker.poll() {
            if self
                .selection
                .pending
                .as_ref()
                .is_some_and(|(pending, _)| *pending == id)
            {
                let (_, owner) = self.selection.pending.take().unwrap();
                let owner_current = match &owner {
                    ClipboardOwner::Input {
                        text,
                        range,
                        generation,
                    } => {
                        *generation == self.selection.generation
                            && *text == self.input.text
                            && self.input.selection_range().as_ref() == Some(range)
                    }
                    ClipboardOwner::Read(generation) => *generation == self.selection.generation,
                    ClipboardOwner::Paste {
                        text,
                        cursor,
                        selection,
                        generation,
                    } => {
                        *generation == self.selection.generation
                            && *text == self.input.text
                            && *cursor == self.input.cursor_byte
                            && *selection == self.input.selection_range()
                            && self.composer_accepts_paste()
                    }
                };
                if !owner_current {
                    return changed;
                }
                match result {
                    Ok(content) => match owner {
                        ClipboardOwner::Input {
                            text,
                            range,
                            generation,
                        } if generation == self.selection.generation => {
                            self.input.clear_selection_if(&text, &range);
                        }
                        ClipboardOwner::Read(generation)
                            if generation == self.selection.generation =>
                        {
                            self.selection.read = None;
                        }
                        ClipboardOwner::Paste { .. } => match content {
                            Some(clipboard::ClipboardContent::Text(text)) => {
                                self.handle_event(Event::Paste(text));
                            }
                            Some(clipboard::ClipboardContent::Image(image)) => {
                                self.paste_clipboard_image(image)
                            }
                            None => {}
                        },
                        _ => {}
                    },
                    Err(clipboard::CopyError::Image(_))
                        if matches!(owner, ClipboardOwner::Paste { .. }) =>
                    {
                        self.report_input_feedback(ComposerFeedback::Submission(
                            messages::tui_paste_image_invalid().into(),
                        ));
                    }
                    Err(_) => {}
                }
                changed = true;
            }
        }
        if let Some((operation, owner)) = self.selection.request.take() {
            let result = match operation {
                clipboard::Operation::Write(text) => worker.request(text),
                clipboard::Operation::Read => worker.request_read(),
            };
            if let Ok(id) = result {
                self.selection.pending = Some((id, owner));
            }
            changed = true;
        }
        changed
    }

    pub(super) fn clipboard_owned(&self) -> bool {
        self.selection.pending.is_some() || self.selection.request.is_some()
    }
    fn clicks(&mut self, mouse: MouseEvent) -> u8 {
        let clicks = self
            .selection
            .last_click
            .filter(|(at, x, y, _)| {
                at.elapsed() < Duration::from_millis(400) && *x == mouse.column && *y == mouse.row
            })
            .map_or(1, |(_, _, _, count)| count % 3 + 1);
        self.selection.last_click = Some((Instant::now(), mouse.column, mouse.row, clicks));
        clicks
    }
    pub(super) fn selection_autoscroll_active(&self) -> bool {
        if self.collaboration.is_open() {
            return false;
        }
        let Some(mouse) = self.selection.pointer else {
            return false;
        };
        let (area, offset, max_offset) = match &self.selection.drag {
            Some(Drag::Input { .. }) => (
                self.input_body,
                self.input.viewport_row,
                self.input
                    .rows(self.input_body.width as usize)
                    .len()
                    .saturating_sub(self.input_body.height as usize),
            ),
            Some(Drag::Conversation { .. }) => (
                self.regions.conversation_content(),
                self.conversation_scroll.offset,
                self.conversation_scroll.max_offset,
            ),
            Some(Drag::Surface(id)) => {
                let Some(surface) = self.readonly_surfaces.iter().find(|s| s.id == *id) else {
                    return false;
                };
                (
                    surface.area,
                    surface.offset,
                    surface
                        .doc
                        .rows
                        .len()
                        .saturating_sub(surface.area.height as usize),
                )
            }
            None => return false,
        };
        area.height > 0
            && ((mouse.row < area.y && offset > 0)
                || (mouse.row >= area.bottom() && offset < max_offset))
    }

    pub(super) fn advance_selection_scroll(&mut self) -> bool {
        if !self.selection_autoscroll_active() {
            return false;
        }
        let mut mouse = self.selection.pointer.unwrap();
        mouse.kind = MouseEventKind::Drag(MouseButton::Left);
        self.handle_selection_event(&Event::Mouse(mouse))
    }

    pub(super) fn handle_selection_event(&mut self, event: &Event) -> bool {
        if self.selection_modal() {
            self.release_reading_selection();
            self.input.clear_selection();
            return false;
        }
        if let Event::Key(key) = event {
            if key.kind == KeyEventKind::Release {
                return false;
            }
            // Only an explicit shortcut reads the clipboard. Terminal-produced text
            // and bracketed Paste events already carry their own payload.
            if matches!(key.code, KeyCode::Char('v' | 'V'))
                && (key.modifiers == KeyModifiers::CONTROL
                    || key.modifiers == KeyModifiers::CONTROL | KeyModifiers::SHIFT)
                && self.composer_accepts_paste()
            {
                if key.kind == KeyEventKind::Press {
                    self.finish_paste_burst();
                    self.queue_paste();
                }
                return true;
            }
            if self.selection_copy_key(*key) {
                return true;
            }
            self.selection.generation = self.selection.generation.wrapping_add(1);
            if matches!(
                key.code,
                KeyCode::F(_)
                    | KeyCode::Tab
                    | KeyCode::Esc
                    | KeyCode::Enter
                    | KeyCode::Char(_)
                    | KeyCode::Backspace
                    | KeyCode::Delete
            ) {
                self.release_reading_selection();
            }
            return false;
        }
        if matches!(event, Event::FocusLost) {
            self.selection.generation = self.selection.generation.wrapping_add(1);
            if let Some(Drag::Conversation { following, .. }) = self.selection.drag.take() {
                if self
                    .selection
                    .read
                    .as_ref()
                    .is_none_or(|read| read.range().is_empty())
                {
                    self.release_reading_selection();
                    self.conversation_scroll.follow_tail = following;
                }
            }
            return false;
        }
        let Event::Mouse(mouse) = event else {
            return false;
        };
        self.selection.pointer = Some(*mouse);
        if mouse.kind == MouseEventKind::Down(MouseButton::Right) {
            if self.has_copy_selection() {
                self.queue_copy();
            } else {
                if self.models.is_none() && contains(self.input_region, mouse.column, mouse.row) {}
                self.queue_paste();
            }
            return true;
        }
        if matches!(
            mouse.kind,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
        ) {
            if let Some(Drag::Conversation { moved, .. }) = &mut self.selection.drag {
                *moved = true;
            }
        }
        let body = self.input_body;
        let content = self.regions.conversation_content();
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let clicks = self.clicks(*mouse);
                self.selection.generation = self.selection.generation.wrapping_add(1);
                if let Some(surface) = self
                    .readonly_surfaces
                    .iter()
                    .find(|s| contains(s.area, mouse.column, mouse.row))
                {
                    let id = surface.id;
                    let byte = surface.doc.hit(
                        surface.offset + usize::from(mouse.row - surface.area.y),
                        mouse.column - surface.area.x,
                    );
                    let origin = unit(&surface.doc.text, byte, clicks);
                    let source = surface.source.clone();
                    self.release_reading_selection();
                    self.input.clear_selection();
                    self.selection.surface = Some((id, source));
                    self.selection.read = Some(ReadSelection {
                        end: origin.end,
                        origin,
                        clicks,
                    });
                    self.selection.drag = Some(Drag::Surface(id));
                    return true;
                }
                if self.models.is_some() {
                    self.release_reading_selection();
                    return false;
                }
                if contains(self.latest_region, mouse.column, mouse.row) {
                    self.release_reading_selection();
                    return false;
                }
                if contains(body, mouse.column, mouse.row)
                    && (!self.running || self.delivery.steering_enabled)
                {
                    self.release_reading_selection();
                    let byte = self.input.hit_test(
                        body.width as usize,
                        self.input.viewport_row + usize::from(mouse.row - body.y),
                        usize::from(mouse.column - body.x),
                    );
                    let raw_byte = self.input.hit_test_raw(
                        body.width as usize,
                        self.input.viewport_row + usize::from(mouse.row - body.y),
                        usize::from(mouse.column - body.x),
                    );
                    let paste = self
                        .input
                        .paste_ranges()
                        .into_iter()
                        .find(|range| range.contains(&raw_byte));
                    self.input.begin_selection(byte, clicks);
                    self.selection.drag = Some(Drag::Input {
                        down: (mouse.column, mouse.row),
                        moved: clicks > 1,
                        paste,
                    });
                    return true;
                }
                self.input.clear_selection();
                if contains(content, mouse.column, mouse.row) {
                    self.selection.surface = None;
                    if self.selection_snapshot.is_none() {
                        self.selection_snapshot = Some(Box::new(DisplaySnapshot {
                            conversation: self.conversation.clone(),
                            activity: self.activity.clone(),
                            active_group: self.active_group,
                            active_answer: self.active_answer,
                            running: self.running,
                        }));
                    }
                    let row = self.conversation_scroll.offset + usize::from(mouse.row - content.y);
                    let doc = &self.conversation_layout.copy_document;
                    let byte = doc.hit(row, mouse.column - content.x);
                    let origin = unit(&doc.text, byte, clicks);
                    self.selection.read = Some(ReadSelection {
                        end: origin.end,
                        origin,
                        clicks,
                    });
                    self.selection.generation = self.selection.generation.wrapping_add(1);
                    let target = self
                        .conversation_layout
                        .lines
                        .get(row)
                        .filter(|line| line.position.field == 0)
                        .map(|line| (line.position.entry, line.position.part))
                        .filter(|target| self.disclosure_targets().contains(target));
                    self.selection.drag = Some(Drag::Conversation {
                        down: (mouse.column, mouse.row),
                        moved: clicks > 1,
                        following: self.conversation_scroll.follow_tail,
                        target,
                    });
                    self.conversation_scroll.follow_tail = false;
                    return true;
                }
                self.release_reading_selection();
            }
            MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left) => {
                let Some(mut drag) = self.selection.drag.take() else {
                    return false;
                };
                let released = mouse.kind == MouseEventKind::Up(MouseButton::Left);
                match &mut drag {
                    Drag::Surface(id) => {
                        if let Some(surface) =
                            self.readonly_surfaces.iter_mut().find(|s| s.id == *id)
                        {
                            let next = if mouse.row < surface.area.y {
                                surface.offset.saturating_sub(1)
                            } else if mouse.row >= surface.area.bottom() {
                                (surface.offset + 1).min(
                                    surface
                                        .doc
                                        .rows
                                        .len()
                                        .saturating_sub(surface.area.height as usize),
                                )
                            } else {
                                surface.offset
                            };
                            surface.offset = next;
                            match *id {
                                "model-details" => {
                                    if let Some(popup) = &mut self.models {
                                        popup.detail_scroll = next.min(u16::MAX as usize) as u16;
                                    }
                                }
                                _ => {}
                            }
                            let byte = surface.doc.hit(
                                surface.offset
                                    + usize::from(
                                        mouse
                                            .row
                                            .saturating_sub(surface.area.y)
                                            .min(surface.area.height.saturating_sub(1)),
                                    ),
                                mouse
                                    .column
                                    .saturating_sub(surface.area.x)
                                    .min(surface.area.width),
                            );
                            if let Some(read) = &mut self.selection.read {
                                let range = unit(&surface.doc.text, byte, read.clicks);
                                read.end = if byte < read.origin.start {
                                    range.start
                                } else {
                                    range.end
                                };
                            }
                        }
                    }
                    Drag::Input { down, moved, paste } => {
                        *moved |= *down != (mouse.column, mouse.row);
                        if released
                            && !*moved
                            && let Some(range) = paste
                            && self.input.expand_paste_at(range.start)
                        {
                            self.reset_slash_completion();
                            return true;
                        }
                        let row = if mouse.row < body.y {
                            self.input.viewport_row.saturating_sub(1)
                        } else if mouse.row >= body.bottom() {
                            self.input.viewport_row + body.height as usize
                        } else {
                            self.input.viewport_row + usize::from(mouse.row - body.y)
                        };
                        let byte = self.input.hit_test(
                            body.width as usize,
                            row,
                            mouse.column.saturating_sub(body.x).min(body.width) as usize,
                        );
                        self.input.extend_selection(byte);
                    }
                    Drag::Conversation {
                        down,
                        moved,
                        following,
                        target,
                    } => {
                        *moved |= *down != (mouse.column, mouse.row);
                        if *moved {
                            if mouse.row < content.y {
                                self.conversation_scroll.offset =
                                    self.conversation_scroll.offset.saturating_sub(1);
                            }
                            if mouse.row >= content.bottom() {
                                self.conversation_scroll.offset =
                                    (self.conversation_scroll.offset + 1).min(
                                        self.conversation_layout
                                            .lines
                                            .len()
                                            .saturating_sub(content.height as usize),
                                    );
                            }
                            let row = self.conversation_scroll.offset
                                + usize::from(
                                    mouse
                                        .row
                                        .saturating_sub(content.y)
                                        .min(content.height.saturating_sub(1)),
                                );
                            let doc = &self.conversation_layout.copy_document;
                            let byte = doc.hit(
                                row,
                                mouse.column.saturating_sub(content.x).min(content.width),
                            );
                            if let Some(read) = &mut self.selection.read {
                                let range = unit(&doc.text, byte, read.clicks);
                                read.end = if byte < read.origin.start {
                                    range.start
                                } else {
                                    range.end
                                };
                            }
                            self.conversation_layout.anchor = None;
                        } else if released {
                            let target = *target;
                            self.release_reading_selection();
                            self.conversation_scroll.follow_tail = *following;
                            if let Some(target) = target {
                                self.toggle_activity(target);
                            }
                        }
                    }
                }
                if !released {
                    self.selection.drag = Some(drag);
                }
                return true;
            }
            _ => {}
        }
        false
    }
    pub(super) fn paint_conversation_selection(&self, frame: &mut ratatui::Frame<'_>) {
        if self.selection.surface.is_some() {
            return;
        }
        let Some(read) = &self.selection.read else {
            return;
        };
        let selected = read.range();
        let doc = &self.conversation_layout.copy_document;
        let area = self.regions.conversation_content();
        for (n, cells) in doc
            .rows
            .iter()
            .enumerate()
            .skip(self.conversation_scroll.offset)
            .take(area.height as usize)
        {
            let y = area.y + (n - self.conversation_scroll.offset) as u16;
            for (x, range) in cells {
                if range.start < selected.end && range.end > selected.start {
                    for dx in 0..doc.text[range.clone()].width().max(1) as u16 {
                        if x + dx < area.width {
                            frame.buffer_mut()[(area.x + x + dx, y)].set_bg(theme::SELECTION);
                        }
                    }
                }
            }
        }
    }
    fn selected_document(&self) -> Option<&CopyDocument> {
        if let Some((id, _)) = &self.selection.surface {
            return self
                .readonly_surfaces
                .iter()
                .find(|s| s.id == *id)
                .map(|s| &s.doc);
        }
        Some(&self.conversation_layout.copy_document)
    }
    pub(super) fn readonly_text(&self, id: &'static str, source: &str) -> String {
        self.selection
            .surface
            .as_ref()
            .filter(|(selected, _)| *selected == id)
            .map_or_else(|| source.to_owned(), |(_, text)| text.clone())
    }
    pub(super) fn register_readonly_surface(
        &mut self,
        id: &'static str,
        area: Rect,
        text: &str,
        offset: usize,
    ) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        self.readonly_surfaces.push(ReadonlySurface {
            id,
            area,
            source: text.to_owned(),
            offset,
            doc: CopyDocument::plain(text, area.width),
        });
    }
    pub(super) fn paint_readonly_selection(&self, frame: &mut ratatui::Frame<'_>) {
        let Some((id, _)) = &self.selection.surface else {
            return;
        };
        let Some(read) = &self.selection.read else {
            return;
        };
        let Some(surface) = self.readonly_surfaces.iter().find(|s| s.id == *id) else {
            return;
        };
        let selected = read.range();
        for (n, cells) in surface
            .doc
            .rows
            .iter()
            .enumerate()
            .skip(surface.offset)
            .take(surface.area.height as usize)
        {
            let y = surface.area.y + (n - surface.offset) as u16;
            for (x, range) in cells {
                if range.start < selected.end && range.end > selected.start {
                    for dx in 0..surface.doc.text[range.clone()].width().max(1) as u16 {
                        if x + dx < surface.area.width {
                            frame.buffer_mut()[(surface.area.x + x + dx, y)]
                                .set_bg(theme::SELECTION);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
