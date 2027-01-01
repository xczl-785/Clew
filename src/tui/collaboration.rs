//! Foreground, read-only collaboration navigation. Parent execution and editors stay owned by TuiState.
use super::*;
use crate::subagent_tools::view::{ChildViewEntry, ChildViewSnapshot, ChildViewState};
use std::collections::BTreeMap;
use tokio::task::JoinHandle;

const REFRESH: Duration = Duration::from_millis(750);

#[derive(Default, Clone, PartialEq, Eq)]
enum Route {
    #[default]
    Parent,
    List,
    Child(String),
}

struct Detail {
    child: ChildViewEntry,
    sequence: u64,
    partial_tail: bool,
    compatibility_warning: bool,
    ui: Box<TuiState>,
    information: bool,
    base: Conversation,
    information_text: String,
    origin: Option<String>,
    saved_reading: Option<(ScrollViewport, Option<ConversationPosition>)>,
    information_dirty: bool,
    has_history: bool,
    disclosure_focus: Option<(usize, usize)>,
}

struct ReadResult {
    parent: String,
    id: String,
    generation: u64,
    result: Result<ChildViewSnapshot, String>,
}

#[derive(Default)]
pub(super) struct CollaborationUi {
    source: Option<CollaborationView>,
    parent: String,
    route: Route,
    generation: u64,
    entries: Vec<ChildViewEntry>,
    loaded: bool,
    error: Option<String>,
    read_error: Option<String>,
    query: String,
    selected: usize,
    list_offset: usize,
    details: BTreeMap<String, Detail>,
    list_task: Option<JoinHandle<Result<Vec<ChildViewEntry>, String>>>,
    read_task: Option<JoinHandle<ReadResult>>,
    next_refresh: Option<Instant>,
    read_next: bool,
    pub summary_area: Rect,
    list_area: Rect,
    rows: Vec<(Rect, String)>,
    back_area: Rect,
    header_back_area: Rect,
    information_area: Rect,
    diagnostic_area: Rect,
    diagnostic_open: bool,
    diagnostic_scroll: u16,
    parent_running: bool,
    parent_revision: usize,
    parent_changed: bool,
}

impl Drop for CollaborationUi {
    fn drop(&mut self) {
        if let Some(task) = &self.list_task {
            task.abort();
        }
        if let Some(task) = &self.read_task {
            task.abort();
        }
    }
}

impl CollaborationUi {
    pub fn bind(&mut self, parent: &str, source: Option<CollaborationView>) {
        let mut next = Self::default();
        next.parent = parent.to_owned();
        next.source = source;
        *self = next;
    }

    pub fn is_open(&self) -> bool {
        self.route != Route::Parent
    }

    pub fn child_open(&self) -> bool {
        matches!(self.route, Route::Child(_))
    }

    pub fn child_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.state != ChildViewState::Closed)
            .count()
    }

    pub fn has_copy_selection(&self) -> bool {
        if let Route::Child(id) = &self.route {
            self.details
                .get(id)
                .is_some_and(|detail| detail.ui.has_copy_selection())
        } else {
            false
        }
    }

    fn ensure_selected(
        &mut self,
        locale: &LocaleSnapshot,
        access: &crate::access_diagnostics::AccessContext,
    ) {
        let Route::Child(id) = &self.route else {
            return;
        };
        if self.details.contains_key(id) {
            return;
        }
        let Some(child) = self.entries.iter().find(|entry| &entry.id == id).cloned() else {
            return;
        };
        let ui = readonly_state(id, "", locale, access);
        self.details.insert(
            id.clone(),
            Detail {
                child,
                sequence: 0,
                partial_tail: false,
                compatibility_warning: false,
                ui: Box::new(ui),
                information: false,
                base: Conversation::default(),
                information_text: String::new(),
                origin: None,
                saved_reading: None,
                information_dirty: false,
                has_history: false,
                disclosure_focus: None,
            },
        );
    }

    pub fn service_clipboard(&mut self, worker: &mut clipboard::ClipboardWorker) -> Option<bool> {
        self.details
            .values_mut()
            .find(|detail| detail.ui.clipboard_owned())
            .map(|detail| detail.ui.service_clipboard(worker))
    }

    pub fn open(&mut self) {
        self.navigate(Route::List);
    }

    fn navigate(&mut self, route: Route) {
        if route == Route::Parent {
            self.parent_changed = false;
        }
        self.route = route;
        self.generation = self.generation.wrapping_add(1);
        self.read_error = None;
        self.diagnostic_open = false;
        self.diagnostic_scroll = 0;
        self.next_refresh = None;
        self.read_next = matches!(self.route, Route::Child(_));
    }

    fn filtered(&self) -> Vec<&ChildViewEntry> {
        let query = self.query.to_lowercase();
        self.entries
            .iter()
            .filter(|entry| {
                entry.state != ChildViewState::Closed
                    && (query.is_empty()
                        || format!(
                            "{} {} {}",
                            entry.name,
                            entry.id,
                            entry.task.as_deref().unwrap_or("")
                        )
                        .to_lowercase()
                        .contains(&query))
            })
            .collect()
    }

    fn selected_id(&self) -> Option<String> {
        self.filtered()
            .get(self.selected)
            .map(|entry| entry.id.clone())
    }

    fn accept_read(
        &mut self,
        result: ReadResult,
        locale: &LocaleSnapshot,
        access: &crate::access_diagnostics::AccessContext,
    ) -> bool {
        if result.parent != self.parent
            || result.generation != self.generation
            || self.route != Route::Child(result.id.clone())
        {
            return false;
        }
        match result.result {
            Err(error) => self.read_error = Some(error),
            Ok(snapshot) => {
                if snapshot.child.id != result.id || snapshot.history.thread_id != result.id {
                    return false;
                }
                self.read_error = None;
                if let Some(detail) = self.details.get_mut(&result.id) {
                    detail.child = snapshot.child.clone();
                    if detail.has_history
                        && detail.sequence == snapshot.history.sequence
                        && detail.partial_tail == snapshot.history.partial_tail
                        && detail.compatibility_warning == snapshot.history.compatibility_warning
                    {
                        return true;
                    }
                }
                let mut ui = readonly_state(
                    &result.id,
                    &snapshot.history.repository.root().display().to_string(),
                    locale,
                    access,
                );
                let restored = snapshot_view(&snapshot.history);
                project_restored_conversation(&mut ui.conversation, &restored.conversation, true);
                let mut information = false;
                let mut information_text = String::new();
                let mut saved_reading = None;
                let mut disclosure_focus = None;
                if let Some(previous) = self.details.remove(&result.id) {
                    ui.conversation_scroll = previous.ui.conversation_scroll;
                    ui.conversation_unread = previous.ui.conversation_unread;
                    if previous.has_history && !previous.ui.conversation_scroll.follow_tail {
                        let new_records =
                            snapshot.history.sequence.saturating_sub(previous.sequence);
                        ui.conversation_unread =
                            ui.conversation_unread.saturating_add(new_records as usize);
                    }
                    for message in &previous.ui.conversation.messages {
                        if let (Some(old), Some(new)) = (
                            previous.ui.conversation.group(message.id),
                            ui.conversation.group_mut(message.id),
                        ) {
                            new.manual = old.manual;
                            new.set_expanded(old.expanded);
                            for node in &old.nodes {
                                if let ActivityNode::Tool(old_tool) = &node.content {
                                    if let Some(ActivityNode::Tool(new_tool)) =
                                        new.node_mut(node.id)
                                    {
                                        new_tool.expanded = old_tool.expanded;
                                    }
                                }
                            }
                        }
                    }
                    information = previous.information;
                    information_text = previous.information_text;
                    saved_reading = previous.saved_reading;
                    disclosure_focus = previous.disclosure_focus;
                    // A read selection keeps its stable display snapshot while the live projection advances.
                    ui.selection = previous.ui.selection;
                    ui.selection_snapshot = previous.ui.selection_snapshot;
                    ui.conversation_layout = previous.ui.conversation_layout;
                    ui.conversation_layout.width = 0;
                }
                let base = ui.conversation.clone();
                self.details.insert(
                    result.id,
                    Detail {
                        child: snapshot.child,
                        sequence: snapshot.history.sequence,
                        partial_tail: snapshot.history.partial_tail,
                        compatibility_warning: snapshot.history.compatibility_warning,
                        ui: Box::new(ui),
                        information,
                        base,
                        information_text,
                        information_dirty: true,
                        has_history: true,
                        disclosure_focus,
                        saved_reading,
                        origin: snapshot
                            .history
                            .subagent_origin
                            .as_ref()
                            .map(|origin| origin.parent_thread_id().to_owned()),
                    },
                );
            }
        }
        true
    }

    fn service(
        &mut self,
        parent: &str,
        locale: &LocaleSnapshot,
        access: &crate::access_diagnostics::AccessContext,
    ) -> bool {
        if self.parent != parent {
            return false;
        }
        let mut changed = false;
        if let Some(result) = self.list_task.as_mut().and_then(|task| task.now_or_never()) {
            self.list_task = None;
            match result {
                Ok(Ok(entries)) => {
                    let selected = self.selected_id();
                    self.entries = entries;
                    self.error = None;
                    self.loaded = true;
                    self.selected = selected
                        .and_then(|id| self.filtered().iter().position(|entry| entry.id == id))
                        .unwrap_or(self.selected)
                        .min(self.filtered().len().saturating_sub(1));
                    for detail in self.details.values_mut() {
                        if let Some(entry) = self
                            .entries
                            .iter()
                            .find(|entry| entry.id == detail.child.id)
                        {
                            detail.child = entry.clone();
                        } else if detail.child.state != ChildViewState::Closed {
                            detail.child.state = ChildViewState::Unavailable;
                            detail.child.reason = Some(locale.format(&messages::agents_missing()));
                        }
                    }
                }
                Ok(Err(error)) => self.error = Some(error),
                Err(error) => self.error = Some(error.to_string()),
            }
            changed = true;
        }
        if let Some(result) = self.read_task.as_mut().and_then(|task| task.now_or_never()) {
            self.read_task = None;
            match result {
                Ok(result) => changed |= self.accept_read(result, locale, access),
                Err(error) => {
                    self.read_error = Some(error.to_string());
                    changed = true;
                }
            }
        }
        let Some(source) = self.source.as_ref() else {
            self.loaded = true;
            return changed;
        };
        if self
            .next_refresh
            .is_none_or(|deadline| Instant::now() >= deadline)
        {
            self.next_refresh = Some(Instant::now() + REFRESH);
            if self.list_task.is_none()
                && self.read_task.is_none()
                && (!self.read_next || !matches!(self.route, Route::Child(_)))
            {
                let source = source.clone();
                self.list_task = Some(tokio::spawn(async move { source.list().await }));
                self.read_next = true;
            }
            if let Route::Child(id) = &self.route
                && self.read_task.is_none()
                && self.list_task.is_none()
            {
                let source = source.clone();
                let parent = self.parent.clone();
                let id = id.clone();
                let generation = self.generation;
                self.read_task = Some(tokio::spawn(async move {
                    let result = source.read(id.clone()).await;
                    ReadResult {
                        parent,
                        id,
                        generation,
                        result,
                    }
                }));
                self.read_next = false;
            }
        }
        changed
    }

    fn event(&mut self, event: Event) -> UiAction {
        if matches!(&event, Event::Key(key) if is_exit_key(*key)) {
            if let Route::Child(id) = &self.route
                && let Some(detail) = self.details.get_mut(id)
                && detail.ui.selection_copy_key(match event {
                    Event::Key(key) => key,
                    _ => unreachable!(),
                })
            {
                return UiAction::Continue;
            }
            return UiAction::Exit;
        }
        if let Event::Key(key) = &event {
            if key.kind != KeyEventKind::Press {
                return UiAction::Continue;
            }
            if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('g') {
                self.navigate(Route::Parent);
                return UiAction::Continue;
            }
            if key.code == KeyCode::Esc {
                if self.route == Route::List && !self.query.is_empty() {
                    self.query.clear();
                    self.selected = 0;
                    return UiAction::Continue;
                }
                self.navigate(if matches!(self.route, Route::Child(_)) {
                    Route::List
                } else {
                    Route::Parent
                });
                return UiAction::Continue;
            }
            if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('r') {
                self.next_refresh = None;
                return UiAction::Continue;
            }
            if key.code == KeyCode::Char('e')
                && key.modifiers.is_empty()
                && (self.error.is_some()
                    || self.read_error.is_some()
                    || matches!(&self.route, Route::Child(id) if self.details.get(id).is_some_and(|detail| detail.child.reason.is_some())))
            {
                self.diagnostic_open = !self.diagnostic_open;
                return UiAction::Continue;
            }
            if self.diagnostic_open
                && (!self.child_open()
                    || matches!(&self.route,Route::Child(id) if !self.details.contains_key(id)))
            {
                match key.code {
                    KeyCode::PageDown => {
                        self.diagnostic_scroll = self.diagnostic_scroll.saturating_add(5)
                    }
                    KeyCode::PageUp => {
                        self.diagnostic_scroll = self.diagnostic_scroll.saturating_sub(5)
                    }
                    KeyCode::Home => self.diagnostic_scroll = 0,
                    _ => {}
                }
            }
        }
        if let Event::Mouse(mouse) = &event
            && matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
            && contains(self.diagnostic_area, mouse.column, mouse.row)
        {
            self.diagnostic_open = !self.diagnostic_open;
            return UiAction::Continue;
        }
        if let Route::Child(id) = self.route.clone() {
            if let Event::Mouse(mouse) = &event
                && matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
            {
                if contains(self.header_back_area, mouse.column, mouse.row) {
                    self.navigate(Route::List);
                    return UiAction::Continue;
                }
                if contains(self.back_area, mouse.column, mouse.row) {
                    self.navigate(Route::Parent);
                    return UiAction::Continue;
                }
                if contains(self.information_area, mouse.column, mouse.row) {
                    if let Some(detail) = self.details.get_mut(&id) {
                        detail.information = !detail.information;
                    }
                    return UiAction::Continue;
                }
            }
            if let Some(detail) = self.details.get_mut(&id) {
                if let Event::Key(key) = &event {
                    match key.code {
                        KeyCode::Tab | KeyCode::BackTab => {
                            let targets = detail.ui.disclosure_targets();
                            if !targets.is_empty() {
                                let old = detail.disclosure_focus.and_then(|focus| {
                                    targets.iter().position(|target| *target == focus)
                                });
                                let reverse = key.code == KeyCode::BackTab
                                    || key.modifiers.contains(KeyModifiers::SHIFT);
                                let next = if reverse {
                                    old.map_or(targets.len() - 1, |old| {
                                        (old + targets.len() - 1) % targets.len()
                                    })
                                } else {
                                    old.map_or(0, |old| (old + 1) % targets.len())
                                };
                                detail.disclosure_focus = Some(targets[next]);
                                reveal_disclosure(detail);
                            }
                        }
                        KeyCode::Enter => {
                            if let Some(focus) = detail.disclosure_focus {
                                detail.ui.toggle_activity(focus);
                            }
                        }
                        KeyCode::Char('i') if key.modifiers.is_empty() => {
                            detail.information = !detail.information
                        }
                        KeyCode::Home => {
                            detail.ui.conversation_layout.anchor = None;
                            detail.ui.conversation_scroll.jump_to_start();
                        }
                        KeyCode::End => detail.ui.return_to_latest(),
                        KeyCode::PageUp => {
                            detail.ui.conversation_layout.anchor = None;
                            detail.ui.conversation_scroll.page_up();
                        }
                        KeyCode::PageDown => {
                            detail.ui.conversation_layout.anchor = None;
                            detail.ui.conversation_scroll.page_down();
                        }
                        _ => {
                            detail.ui.handle_selection_event(&event);
                        }
                    }
                } else if !matches!(event, Event::Paste(_))
                    && !detail.ui.handle_selection_event(&event)
                {
                    if let Event::Mouse(mouse) = event {
                        detail.ui.handle_mouse(mouse);
                    }
                }
            }
            return UiAction::Continue;
        }
        match event {
            Event::Key(key) => match key.code {
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => {
                    self.selected = (self.selected + 1).min(self.filtered().len().saturating_sub(1))
                }
                KeyCode::Home => self.selected = 0,
                KeyCode::End => self.selected = self.filtered().len().saturating_sub(1),
                KeyCode::Enter => {
                    if let Some(id) = self.selected_id() {
                        self.navigate(Route::Child(id));
                    }
                }
                KeyCode::Backspace => {
                    self.query.pop();
                    self.selected = 0;
                }
                KeyCode::Char(c)
                    if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
                {
                    self.query.push(c);
                    self.selected = 0;
                }
                _ => {}
            },
            Event::Paste(text) => {
                self.query.push_str(&text.replace(['\r', '\n'], " "));
                self.selected = 0;
            }
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    if contains(self.back_area, mouse.column, mouse.row) {
                        self.navigate(Route::Parent);
                    } else if let Some((_, id)) = self
                        .rows
                        .iter()
                        .find(|(area, _)| contains(*area, mouse.column, mouse.row))
                    {
                        self.navigate(Route::Child(id.clone()));
                    }
                }
                MouseEventKind::ScrollUp => self.selected = self.selected.saturating_sub(1),
                MouseEventKind::ScrollDown => {
                    self.selected = (self.selected + 1).min(self.filtered().len().saturating_sub(1))
                }
                _ => {}
            },
            _ => {}
        }
        UiAction::Continue
    }

    pub fn draw_summary(
        &mut self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        locale: &LocaleSnapshot,
    ) {
        self.summary_area = area;
        let count = self.child_count();
        let running = self
            .entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.state,
                    ChildViewState::Running | ChildViewState::Creating
                )
            })
            .count();
        frame.render_widget(
            Paragraph::new(format!(
                "  ▸ {}",
                locale.format(&messages::agents_summary(count as u64, running as u64))
            ))
            .style(Style::default().fg(theme::ACCENT)),
            area,
        );
    }

    fn parent_label(&self, locale: &LocaleSnapshot) -> String {
        let label = locale.format(&messages::agents_back());
        if self.parent_running {
            format!(
                "‹ {label} · {}",
                locale.format(&messages::agents_parent_running())
            )
        } else if self.parent_changed {
            format!(
                "‹ {label} · {}",
                locale.format(&messages::agents_parent_updated())
            )
        } else {
            format!("‹ {label}")
        }
    }

    fn draw(&mut self, frame: &mut ratatui::Frame<'_>, locale: &LocaleSnapshot) {
        self.rows.clear();
        self.information_area = Rect::default();
        self.diagnostic_area = Rect::default();
        self.back_area = Rect::default();
        self.header_back_area = Rect::default();
        let screen = frame.area();
        if let Route::Child(id) = &self.route {
            frame.render_widget(
                Block::default().style(Style::default().fg(theme::TEXT).bg(theme::BACKGROUND)),
                screen,
            );
            let header = Rect::new(
                screen.x + 2,
                screen.y,
                screen.width.saturating_sub(4),
                1.min(screen.height),
            );
            self.back_area = Rect::new(header.x, header.y, 2.min(header.width), header.height);
            self.header_back_area = self.back_area;
            let mut top = screen.y.saturating_add(3);
            if let Some(detail) = self.details.get_mut(id) {
                if detail.ui.locale.id() != locale.id()
                    || detail.ui.locale.revision() != locale.revision()
                {
                    detail.ui.conversation_layout.width = 0;
                    detail.ui.locale = locale.clone();
                }
                let suffix = format!(
                    "{}   {}",
                    state_label(detail.child.state, locale),
                    locale.format(&messages::agents_readonly())
                );
                let name_width = header.width.saturating_sub((suffix.width() + 6) as u16);
                let title = format!(
                    "\u{2039}  {} \u{b7} {}",
                    truncate_columns(&detail.child.name, name_width),
                    suffix
                );
                frame.render_widget(
                    Paragraph::new(title).style(Style::default().fg(theme::ACCENT)),
                    header,
                );
                self.information_area = Rect::new(header.x, screen.y + 1, header.width, 1);
                frame.render_widget(
                    Paragraph::new(format!(
                        "{} {}",
                        if detail.information { "▾" } else { "▸" },
                        locale.format(&messages::agents_information())
                    ))
                    .style(Style::default().fg(theme::MUTED)),
                    self.information_area,
                );
                let mut information = if detail.information {
                    let unknown = locale.format(&messages::agents_unknown());
                    format!(
                        "{}: {}\n{}: {}\n{}: {}\n{}: {}\n{}: {}",
                        locale.format(&messages::agents_task()),
                        detail.child.task.as_deref().unwrap_or(&unknown),
                        locale.format(&messages::agents_model()),
                        detail.child.model.as_deref().unwrap_or(&unknown),
                        locale.format(&messages::agents_id()),
                        detail.child.id,
                        locale.format(&messages::agents_parent()),
                        detail.origin.as_deref().unwrap_or(&unknown),
                        locale.format(&messages::agents_activity()),
                        if detail.has_history {
                            format!("#{}", detail.sequence)
                        } else {
                            unknown.clone()
                        }
                    )
                } else {
                    String::new()
                };
                if self.diagnostic_open
                    && let Some(reason) = self.read_error.as_ref().or(detail.child.reason.as_ref())
                {
                    if !information.is_empty() {
                        information.push_str("\n\n");
                    }
                    information.push_str(&locale.format(&messages::agents_error(reason)));
                }
                if detail.information_dirty || detail.information_text != information {
                    if detail.information_text.is_empty() && !information.is_empty() {
                        let anchor = detail.ui.conversation_layout.anchor.or_else(|| {
                            detail
                                .ui
                                .conversation_layout
                                .lines
                                .get(detail.ui.conversation_scroll.offset)
                                .map(|line| line.position)
                        });
                        detail.saved_reading = Some((detail.ui.conversation_scroll, anchor));
                        detail.ui.conversation_scroll.jump_to_start();
                        detail.ui.conversation_layout = ConversationLayoutCache::default();
                    } else if !detail.information_text.is_empty() && information.is_empty() {
                        if let Some((scroll, anchor)) = detail.saved_reading.take() {
                            detail.ui.conversation_scroll = scroll;
                            detail.ui.conversation_layout = ConversationLayoutCache::default();
                            detail.ui.conversation_layout.anchor = anchor;
                            detail.ui.conversation_layout.projected_offset = scroll.offset;
                        }
                    }
                    detail.information_text = information.clone();
                    detail.information_dirty = false;
                    copy_disclosure(&detail.ui.conversation, &mut detail.base);
                    detail.ui.conversation = detail.base.clone();
                    if !information.is_empty() {
                        detail.ui.conversation.push_message(
                            MessagePresentation::System,
                            "",
                            &information,
                            DeliveryState::Delivered,
                        );
                        if let Some(message) = detail.ui.conversation.messages.pop() {
                            detail.ui.conversation.messages.insert(0, message);
                        }
                    }
                    detail.ui.conversation_layout.width = 0;
                }
                if self.read_error.is_some() || detail.child.reason.is_some() {
                    self.diagnostic_area = Rect::new(header.x, top, header.width, 1);
                    frame.render_widget(
                        Paragraph::new(format!(
                            "{} {}",
                            if self.diagnostic_open { "▾" } else { "▸" },
                            locale.format(&messages::agents_error_summary())
                        ))
                        .style(Style::default().fg(theme::ERROR)),
                        self.diagnostic_area,
                    );
                    top += 1;
                } else if detail.compatibility_warning {
                    frame.render_widget(
                        Paragraph::new(locale.format(&messages::timeline_recovery_compatibility()))
                            .style(Style::default().fg(theme::WARNING)),
                        Rect::new(header.x, top, header.width, 1),
                    );
                    top += 1;
                } else if detail.partial_tail {
                    frame.render_widget(
                        Paragraph::new(locale.format(&messages::agents_partial()))
                            .style(Style::default().fg(theme::WARNING)),
                        Rect::new(header.x, top, header.width, 1),
                    );
                    top += 1;
                }
                let body = Rect::new(
                    screen.x,
                    top,
                    screen.width,
                    screen.bottom().saturating_sub(top + 2),
                );
                draw_body(frame, body, &mut detail.ui);
                if !detail.has_history
                    && !detail.information
                    && !self.diagnostic_open
                    && self.read_error.is_none()
                {
                    frame.render_widget(
                        Paragraph::new(locale.format(&messages::agents_loading()))
                            .style(Style::default().fg(theme::MUTED)),
                        detail.ui.regions.conversation_content(),
                    );
                }
                if let Some(focus) = detail.disclosure_focus {
                    let content = detail.ui.regions.conversation_content();
                    if let Some(row) = detail
                        .ui
                        .conversation_layout
                        .lines
                        .iter()
                        .skip(detail.ui.conversation_scroll.offset)
                        .take(usize::from(content.height))
                        .position(|line| (line.position.entry, line.position.part) == focus)
                    {
                        if content.x > screen.x {
                            frame.buffer_mut()[(content.x - 1, content.y + row as u16)]
                                .set_symbol("›")
                                .set_fg(theme::ACCENT);
                        }
                    }
                }
            } else {
                frame.render_widget(
                    Paragraph::new(format!("‹  {}", locale.format(&messages::agents_title()))),
                    header,
                );
                self.diagnostic_area = Rect::new(header.x, top, header.width, 1);
                let message = self
                    .read_error
                    .as_ref()
                    .map(|error| {
                        if self.diagnostic_open {
                            locale.format(&messages::agents_error(error))
                        } else {
                            format!("▸ {}", locale.format(&messages::agents_error_summary()))
                        }
                    })
                    .unwrap_or_else(|| locale.format(&messages::agents_loading()));
                frame.render_widget(
                    Paragraph::new(message)
                        .wrap(ratatui::widgets::Wrap { trim: false })
                        .scroll((self.diagnostic_scroll, 0)),
                    Rect::new(
                        header.x,
                        top,
                        header.width,
                        screen.bottom().saturating_sub(top + 2),
                    ),
                );
            }
            self.back_area =
                Rect::new(header.x, screen.bottom().saturating_sub(2), header.width, 1);
            frame.render_widget(
                Paragraph::new(self.parent_label(locale)).style(Style::default().fg(theme::ACCENT)),
                self.back_area,
            );
            frame.render_widget(
                Paragraph::new(locale.format(&messages::agents_detail_hint()))
                    .style(Style::default().fg(theme::MUTED)),
                Rect::new(header.x, screen.bottom().saturating_sub(1), header.width, 1),
            );
            return;
        }
        modal::dim(frame);
        let area = centered_rect(80, 75, screen);
        self.list_area = area;
        frame.render_widget(Clear, area);
        frame.render_widget(
            Block::default()
                .borders(Borders::ALL)
                .style(Style::default().fg(theme::LINE).bg(theme::PANEL))
                .title(format!(" {} ", locale.format(&messages::agents_title()))),
            area,
        );
        let content = Rect::new(
            area.x + 2,
            area.y + 1,
            area.width.saturating_sub(4),
            area.height.saturating_sub(2),
        );
        self.back_area = Rect::new(content.x, content.y, content.width, 1);
        frame.render_widget(
            Paragraph::new(self.parent_label(locale)).style(Style::default().fg(theme::MUTED)),
            self.back_area,
        );
        let search = Rect::new(content.x, content.y + 2, content.width, 1);
        frame.render_widget(
            Paragraph::new(format!(
                "{}  {}",
                locale.format(&messages::agents_search()),
                self.query
            ))
            .style(Style::default().fg(theme::ACCENT)),
            search,
        );
        let list = Rect::new(
            content.x,
            search.y + 2,
            content.width,
            content.height.saturating_sub(6),
        );
        let entries = self.filtered();
        let slots = usize::from(list.height / 2).max(1);
        let offset = if self.selected < self.list_offset {
            self.selected
        } else if self.selected >= self.list_offset + slots {
            self.selected + 1 - slots
        } else {
            self.list_offset
        };
        let mut rows = Vec::new();
        let message = self
            .error
            .as_ref()
            .map(|reason| {
                if self.diagnostic_open {
                    locale.format(&messages::agents_error(reason))
                } else {
                    format!("▸ {}", locale.format(&messages::agents_error_summary()))
                }
            })
            .or_else(|| {
                if !self.loaded {
                    Some(locale.format(&messages::agents_loading()))
                } else if entries.is_empty() {
                    Some(locale.format(&if self.query.is_empty() {
                        messages::agents_empty()
                    } else {
                        messages::agents_no_match()
                    }))
                } else {
                    None
                }
            });
        if let Some(message) = message {
            if self.error.is_some() {
                self.diagnostic_area = Rect::new(list.x, list.y, list.width, 1);
            }
            frame.render_widget(
                Paragraph::new(message)
                    .style(Style::default().fg(if self.error.is_some() {
                        theme::ERROR
                    } else {
                        theme::MUTED
                    }))
                    .wrap(ratatui::widgets::Wrap { trim: false })
                    .scroll((self.diagnostic_scroll, 0)),
                list,
            );
        } else {
            for (index, entry) in entries.iter().enumerate().skip(offset).take(slots) {
                let y = list.y + ((index - offset) * 2) as u16;
                if y >= list.bottom() {
                    break;
                }
                let area = Rect::new(list.x, y, list.width, 2.min(list.bottom() - y));
                let first = format!(
                    "{} {} · {}",
                    if index == self.selected { "›" } else { " " },
                    entry.name,
                    state_label(entry.state, locale)
                );
                let second = format!(
                    "  {}",
                    entry
                        .task
                        .as_deref()
                        .unwrap_or(&locale.format(&messages::agents_unknown()))
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                frame.render_widget(
                    Paragraph::new(format!(
                        "{}\n{}",
                        truncate_columns(&first, area.width),
                        truncate_columns(&second, area.width)
                    ))
                    .style(Style::default().fg(theme::TEXT).bg(
                        if index == self.selected {
                            theme::SELECTED
                        } else {
                            theme::PANEL
                        },
                    )),
                    area,
                );
                rows.push((area, entry.id.clone()));
            }
        }
        self.rows = rows;
        self.list_offset = offset;
        frame.render_widget(
            Paragraph::new(locale.format(&messages::agents_list_hint()))
                .style(Style::default().fg(theme::MUTED)),
            Rect::new(
                content.x,
                content.bottom().saturating_sub(1),
                content.width,
                1,
            ),
        );
        frame.set_cursor_position((
            search.x
                + (locale.format(&messages::agents_search()).width() + 2 + self.query.width())
                    .min(usize::from(search.width.saturating_sub(1))) as u16,
            search.y,
        ));
    }
}

fn state_label(state: ChildViewState, locale: &LocaleSnapshot) -> String {
    locale.format(&match state {
        ChildViewState::Creating => messages::agents_creating(),
        ChildViewState::Running => messages::agents_running(),
        ChildViewState::Idle => messages::agents_idle(),
        ChildViewState::Failed => messages::agents_failed(),
        ChildViewState::Closing => messages::agents_closing(),
        ChildViewState::Unloaded => messages::agents_unloaded(),
        ChildViewState::Unavailable => messages::agents_unavailable(),
        ChildViewState::Closed => messages::agents_closed(),
    })
}

impl TuiState {
    pub(super) fn service_collaboration(&mut self) -> bool {
        let revision = self
            .conversation
            .messages
            .iter()
            .fold(self.conversation.len(), |sum, message| {
                sum.wrapping_add(message.revision as usize)
            });
        let changed = self.collaboration.parent_revision != revision
            || self.collaboration.parent_running != self.running;
        if changed && self.collaboration.is_open() {
            self.collaboration.parent_changed = true;
        }
        self.collaboration.parent_revision = revision;
        self.collaboration.parent_running = self.running;
        self.collaboration
            .service(&self.thread_id, &self.locale, &self.access_context)
            || (changed && self.collaboration.is_open())
    }
    pub(super) fn handle_collaboration_event(&mut self, event: Event) -> UiAction {
        self.collaboration.event(event)
    }
    pub(super) fn draw_collaboration(&mut self, frame: &mut ratatui::Frame<'_>) {
        self.collaboration
            .ensure_selected(&self.locale, &self.access_context);
        self.collaboration.draw(frame, &self.locale);
    }
}

fn readonly_state(
    id: &str,
    repository: &str,
    locale: &LocaleSnapshot,
    access: &crate::access_diagnostics::AccessContext,
) -> TuiState {
    let mut ui = TuiState::new(TuiMetadata {
        access_context: *access,
        thread_id: id.into(),
        session_id: "readonly".into(),
        repository_root: repository.into(),
        model_presentation: None,
        model_profiles: Vec::new(),
        user_images_supported: None,
        restored_session: None,
        recovery_events: Vec::new(),
        instruction_notice: None,
        initial_question: None,
    });
    ui.locale = locale.clone();
    ui.running = true;
    ui.collaboration_readonly = true;
    ui
}

fn reveal_disclosure(detail: &mut Detail) {
    let Some(focus) = detail.disclosure_focus else {
        return;
    };
    if let Some(row) = detail
        .ui
        .conversation_layout
        .lines
        .iter()
        .position(|line| (line.position.entry, line.position.part) == focus)
    {
        let viewport = &mut detail.ui.conversation_scroll;
        if row < viewport.offset || row >= viewport.offset + viewport.viewport_lines {
            viewport.offset = row.min(viewport.max_offset);
            viewport.follow_tail = false;
            detail.ui.conversation_layout.anchor =
                Some(detail.ui.conversation_layout.lines[row].position);
            detail.ui.conversation_layout.projected_offset = viewport.offset;
        }
    }
}

fn copy_disclosure(from: &Conversation, to: &mut Conversation) {
    for message in &from.messages {
        if let (Some(old), Some(new)) = (from.group(message.id), to.group_mut(message.id)) {
            new.manual = old.manual;
            new.set_expanded(old.expanded);
            for node in &old.nodes {
                if let ActivityNode::Tool(old_tool) = &node.content {
                    if let Some(ActivityNode::Tool(new_tool)) = new.node_mut(node.id) {
                        new_tool.expanded = old_tool.expanded;
                    }
                }
            }
        }
    }
}

fn snapshot_view(snapshot: &clew::ThreadDisplaySnapshot) -> RestoredSessionView {
    use RestoredConversationEntry as R;
    use clew::ThreadDisplayEntry as E;
    let conversation = snapshot
        .entries
        .iter()
        .map(|entry| match entry {
            E::SessionBoundary { session_id } => R::SessionBoundary(session_id.clone()),
            E::TurnStarted {
                task_kind,
                session_id,
                turn_id,
            } => R::TurnStarted {
                task_kind: *task_kind,
                session_id: session_id.clone(),
                turn_id: *turn_id,
            },
            E::TurnCompleted { elapsed_ms } => R::TurnCompleted {
                elapsed_ms: *elapsed_ms,
            },
            E::UserMessage(content) => R::UserMessage(content.clone()),
            E::UserMessageWithImages {
                content,
                attachments,
            } => R::UserMessageWithImages {
                content: content.clone(),
                attachments: attachments.clone(),
            },
            E::CollaborationMessage(message) => R::CollaborationMessage(message.clone()),
            E::PeerThreadMessage(input) => R::PeerThreadMessage(input.clone()),
            E::AssistantMessage { content, delivered } => R::AssistantMessage {
                content: content.clone(),
                delivered: *delivered,
            },
            E::AssistantProcessMessage {
                session_id,
                turn_id,
                message_id,
                content,
            } => R::AssistantProcessMessage {
                session_id: session_id.clone(),
                turn_id: *turn_id,
                message_id: message_id.clone(),
                content: content.clone(),
            },
            E::ToolCalls { count } => R::ToolCalls { count: *count },
            E::ToolOutput { is_error } => R::ToolOutput {
                is_error: *is_error,
            },
            E::ToolCall(tool) => R::ToolCall(tool.clone()),
            E::CommandActivity(activity) => R::CommandActivity(activity.clone()),
            E::CallOutcomeUnknown => R::CallOutcomeUnknown,
            E::TurnFailed { kind } => R::TurnFailed(kind.clone()),
            E::TurnCancelled => R::TurnCancelled,
            E::Interrupted => R::Interrupted,
            E::CompactionCheckpoint { sequence } => R::CompactionBoundary {
                sequence: Some(*sequence),
            },
        })
        .collect();
    RestoredSessionView {
        usage: Default::default(),
        history_entries: snapshot.entries.len(),
        conversation,
        context: None,
    }
}

#[cfg(test)]
#[path = "collaboration_tests.rs"]
mod tests;
