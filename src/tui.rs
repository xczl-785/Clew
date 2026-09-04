use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use codebase_agent::{
    Agent, ConversationCatalog, Model, ObservationDeliveryError, RunObservation, RunObserver,
    ThreadRecoveryEvent, ToolExecutor, TraceEvent, TurnError,
};
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::{FutureExt, StreamExt};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, List, ListItem, ListState, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};
use unicode_width::UnicodeWidthChar;

pub struct ChannelObserver(UnboundedSender<RunObservation>);

impl RunObserver for ChannelObserver {
    fn observe(&mut self, observation: &RunObservation) -> Result<(), ObservationDeliveryError> {
        self.0
            .unbounded_send(observation.clone())
            .map_err(|_| ObservationDeliveryError)
    }
}

pub fn observation_channel() -> (ChannelObserver, UnboundedReceiver<RunObservation>) {
    let (sender, receiver) = unbounded();
    (ChannelObserver(sender), receiver)
}

pub struct TuiMetadata {
    pub thread_id: String,
    pub session_id: String,
    pub repository_root: String,
    pub restored_history_entries: Option<usize>,
    pub recovery_events: Vec<ThreadRecoveryEvent>,
    pub initial_question: Option<String>,
    pub initial_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiOutcome {
    Exit,
    NewConversation,
    StartConversation(String),
    SwitchConversation(PathBuf),
}

pub struct ManagedTuiContext {
    pub catalog: ConversationCatalog,
    pub current_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
struct SlashCommand {
    name: &'static str,
    description: &'static str,
}

const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: "/sessions",
        description: "open conversations",
    },
    SlashCommand {
        name: "/session",
        description: "open conversations",
    },
    SlashCommand {
        name: "/list",
        description: "open conversations",
    },
    SlashCommand {
        name: "/resume",
        description: "open conversations",
    },
    SlashCommand {
        name: "/continue",
        description: "open conversations",
    },
    SlashCommand {
        name: "/new",
        description: "start a blank conversation",
    },
    SlashCommand {
        name: "/clear",
        description: "start a blank conversation",
    },
];

pub async fn run<M, T>(
    mut agent: Agent<M, T>,
    mut observations: UnboundedReceiver<RunObservation>,
    metadata: TuiMetadata,
    managed: Option<ManagedTuiContext>,
) -> Result<TuiOutcome, String>
where
    M: Model,
    T: ToolExecutor,
{
    enable_raw_mode().map_err(|error| format!("failed to enable terminal raw mode: {error}"))?;
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, EnterAlternateScreen) {
        let _ = disable_raw_mode();
        return Err(format!("failed to enter alternate screen: {error}"));
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(error) => {
            let _ = disable_raw_mode();
            let mut stdout = io::stdout();
            let _ = execute!(stdout, LeaveAlternateScreen);
            return Err(format!("failed to initialize terminal: {error}"));
        }
    };

    let result = run_loop(
        &mut terminal,
        &mut agent,
        &mut observations,
        metadata,
        managed.as_ref(),
    )
    .await;
    let raw_mode_result = disable_raw_mode();
    let screen_result = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let cursor_result = terminal.show_cursor();
    result
        .and_then(|outcome| {
            raw_mode_result
                .map_err(|error| format!("failed to restore terminal: {error}"))
                .map(|()| outcome)
        })
        .and_then(|outcome| {
            screen_result
                .map_err(|error| format!("failed to leave screen: {error}"))
                .map(|()| outcome)
        })
        .and_then(|outcome| {
            cursor_result
                .map_err(|error| format!("failed to show cursor: {error}"))
                .map(|()| outcome)
        })
}

async fn run_loop<M, T>(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    agent: &mut Agent<M, T>,
    observations: &mut UnboundedReceiver<RunObservation>,
    mut metadata: TuiMetadata,
    managed: Option<&ManagedTuiContext>,
) -> Result<TuiOutcome, String>
where
    M: Model,
    T: ToolExecutor,
{
    let mut initial_question = metadata.initial_question.take();
    let mut state = TuiState::new(metadata);
    state.managed_commands = managed.is_some();
    let mut events = EventStream::new();

    loop {
        terminal
            .draw(|frame| draw(frame, &mut state))
            .map_err(|error| format!("terminal draw failed: {error}"))?;
        let action = if let Some(question) = initial_question.take() {
            UiAction::Submit(question)
        } else {
            let event = events
                .next()
                .await
                .ok_or_else(|| "terminal event stream closed".to_owned())?
                .map_err(|error| format!("terminal input failed: {error}"))?;
            let Event::Key(key) = event else {
                continue;
            };
            state.handle_key(key)
        };
        match action {
            UiAction::Continue => {}
            UiAction::Exit => return Ok(TuiOutcome::Exit),
            UiAction::NewConversation => return Ok(TuiOutcome::NewConversation),
            UiAction::SwitchConversation(path) => {
                return Ok(TuiOutcome::SwitchConversation(path));
            }
            UiAction::OpenSessions => refresh_sessions(&mut state, managed),
            UiAction::DeleteConversation(path) => {
                if let Some(managed) = managed {
                    match managed
                        .catalog
                        .delete(&path, managed.current_path.as_deref())
                    {
                        Ok(()) => {
                            state.status = "conversation deleted".to_owned();
                            refresh_sessions(&mut state, Some(managed));
                        }
                        Err(error) => state.status = format!("delete failed: {error:?}"),
                    }
                }
            }
            UiAction::Submit(question) => {
                state.begin_turn(question.clone());
                let mut turn = Box::pin(agent.run_turn(question));
                loop {
                    terminal
                        .draw(|frame| draw(frame, &mut state))
                        .map_err(|error| format!("terminal draw failed: {error}"))?;
                    tokio::select! {
                        observation = observations.next() => {
                            if let Some(observation) = observation {
                                state.observe(observation);
                            }
                        }
                        event = events.next() => {
                            let event = event
                                .ok_or_else(|| "terminal event stream closed".to_owned())?
                                .map_err(|error| format!("terminal input failed: {error}"))?;
                            if let Event::Key(key) = event {
                                let _ = state.handle_key(key);
                            }
                        }
                        result = &mut turn => {
                            while let Some(Some(observation)) = observations.next().now_or_never() {
                                state.observe(observation);
                            }
                            state.finish_turn(result);
                            break;
                        }
                    }
                }
            }
        }
    }
}

pub async fn run_blank(
    metadata: TuiMetadata,
    managed: ManagedTuiContext,
) -> Result<TuiOutcome, String> {
    enable_raw_mode().map_err(|error| format!("failed to enable terminal raw mode: {error}"))?;
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, EnterAlternateScreen) {
        let _ = disable_raw_mode();
        return Err(format!("failed to enter alternate screen: {error}"));
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(error) => {
            let _ = disable_raw_mode();
            let mut stdout = io::stdout();
            let _ = execute!(stdout, LeaveAlternateScreen);
            return Err(format!("failed to initialize terminal: {error}"));
        }
    };
    let result = run_blank_loop(&mut terminal, metadata, &managed).await;
    let raw_mode_result = disable_raw_mode();
    let screen_result = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let cursor_result = terminal.show_cursor();
    result
        .and_then(|outcome| {
            raw_mode_result
                .map_err(|error| format!("failed to restore terminal: {error}"))
                .map(|()| outcome)
        })
        .and_then(|outcome| {
            screen_result
                .map_err(|error| format!("failed to leave screen: {error}"))
                .map(|()| outcome)
        })
        .and_then(|outcome| {
            cursor_result
                .map_err(|error| format!("failed to show cursor: {error}"))
                .map(|()| outcome)
        })
}

async fn run_blank_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    metadata: TuiMetadata,
    managed: &ManagedTuiContext,
) -> Result<TuiOutcome, String> {
    let mut state = TuiState::new(metadata);
    state.managed_commands = true;
    let mut events = EventStream::new();
    loop {
        terminal
            .draw(|frame| draw(frame, &mut state))
            .map_err(|error| format!("terminal draw failed: {error}"))?;
        let event = events
            .next()
            .await
            .ok_or_else(|| "terminal event stream closed".to_owned())?
            .map_err(|error| format!("terminal input failed: {error}"))?;
        let Event::Key(key) = event else {
            continue;
        };
        match state.handle_key(key) {
            UiAction::Continue | UiAction::NewConversation => {}
            UiAction::Exit => return Ok(TuiOutcome::Exit),
            UiAction::Submit(question) => return Ok(TuiOutcome::StartConversation(question)),
            UiAction::SwitchConversation(path) => {
                return Ok(TuiOutcome::SwitchConversation(path));
            }
            UiAction::OpenSessions => refresh_sessions(&mut state, Some(managed)),
            UiAction::DeleteConversation(path) => match managed.catalog.delete(&path, None) {
                Ok(()) => {
                    state.status = "conversation deleted".to_owned();
                    refresh_sessions(&mut state, Some(managed));
                }
                Err(error) => state.status = format!("delete failed: {error:?}"),
            },
        }
    }
}

fn refresh_sessions(state: &mut TuiState, managed: Option<&ManagedTuiContext>) {
    let Some(managed) = managed else {
        state.status = "conversation list is available in managed TUI mode".to_owned();
        return;
    };
    match managed.catalog.list() {
        Ok(entries) => {
            let items = entries
                .into_iter()
                .map(|entry| {
                    let current = managed.current_path.as_deref() == Some(entry.path());
                    let available = entry.thread_id().is_some();
                    let label = entry.thread_id().map(str::to_owned).unwrap_or_else(|| {
                        entry
                            .path()
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                    SessionListItem {
                        path: entry.path().to_path_buf(),
                        label: format!(
                            "{} · {} history entries",
                            label,
                            entry
                                .history_len()
                                .map(|value| value.to_string())
                                .unwrap_or_else(|| "unknown".to_owned())
                        ),
                        available,
                        current,
                    }
                })
                .collect();
            state.open_sessions(items);
        }
        Err(error) => state.status = format!("conversation list failed: {error:?}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Input,
    Conversation,
    Timeline,
}

enum UiAction {
    Continue,
    Submit(String),
    OpenSessions,
    NewConversation,
    SwitchConversation(PathBuf),
    DeleteConversation(PathBuf),
    Exit,
}

#[derive(Debug, Clone)]
pub struct SessionListItem {
    pub path: PathBuf,
    pub label: String,
    pub available: bool,
    pub current: bool,
}

struct SessionPopup {
    items: Vec<SessionListItem>,
    selected: usize,
    delete_armed: bool,
}

#[derive(Default)]
struct ToolDetail {
    tool_name: String,
    arguments: Option<String>,
    output: Option<String>,
    is_error: bool,
}

struct TimelineItem {
    label: String,
    call_id: Option<u64>,
}

struct TuiState {
    thread_id: String,
    session_id: String,
    repository_root: String,
    input: String,
    conversation: Vec<String>,
    timeline: Vec<TimelineItem>,
    details: BTreeMap<u64, ToolDetail>,
    selected_timeline: Option<usize>,
    focus: Focus,
    running: bool,
    detail_expanded: bool,
    conversation_scroll: u16,
    detail_scroll: u16,
    status: String,
    sessions: Option<SessionPopup>,
    managed_commands: bool,
    slash_selection: usize,
    slash_completion_hidden: bool,
}

impl TuiState {
    fn new(metadata: TuiMetadata) -> Self {
        let conversation = metadata
            .restored_history_entries
            .map(|entries| {
                vec![format!(
                    "System\nResumed the Thread with {entries} model-visible history entries. This process created the new Session {}.",
                    metadata.session_id
                )]
            })
            .unwrap_or_default();
        let mut state = Self {
            thread_id: metadata.thread_id,
            session_id: metadata.session_id,
            repository_root: metadata.repository_root,
            input: String::new(),
            conversation,
            timeline: Vec::new(),
            details: BTreeMap::new(),
            selected_timeline: None,
            focus: Focus::Input,
            running: false,
            detail_expanded: false,
            conversation_scroll: 0,
            detail_scroll: 0,
            status: metadata
                .initial_status
                .unwrap_or_else(|| "ready".to_owned()),
            sessions: None,
            managed_commands: false,
            slash_selection: 0,
            slash_completion_hidden: false,
        };
        for event in metadata.recovery_events {
            state.timeline.push(TimelineItem {
                label: format_recovery_event(&event),
                call_id: None,
            });
        }
        if !state.timeline.is_empty() {
            state.selected_timeline = Some(state.timeline.len() - 1);
        }
        state
    }

    fn handle_key(&mut self, key: KeyEvent) -> UiAction {
        if key.kind != KeyEventKind::Press {
            return UiAction::Continue;
        }
        if self.sessions.is_some() {
            return self.handle_session_key(key);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
            if self.running {
                self.status = "turn running; normal exit is available when it finishes".to_owned();
                return UiAction::Continue;
            }
            return UiAction::Exit;
        }
        if key.code == KeyCode::Tab {
            self.focus = match self.focus {
                Focus::Input => Focus::Conversation,
                Focus::Conversation => Focus::Timeline,
                Focus::Timeline => Focus::Input,
            };
            return UiAction::Continue;
        }

        match self.focus {
            Focus::Input if !self.running => match key.code {
                KeyCode::Enter => {
                    let is_exact_command = self.managed_commands
                        && SLASH_COMMANDS
                            .iter()
                            .any(|command| command.name == self.input);
                    if !self.slash_completion_hidden && !is_exact_command {
                        let suggestions = self.slash_suggestions();
                        if let Some(command) = suggestions.get(self.slash_selection)
                            && command.name != self.input
                        {
                            self.input = command.name.to_owned();
                            self.slash_completion_hidden = true;
                            return UiAction::Continue;
                        }
                    }
                    let question = self.input.trim().to_owned();
                    if question.is_empty() {
                        UiAction::Continue
                    } else {
                        self.input.clear();
                        self.slash_selection = 0;
                        self.slash_completion_hidden = false;
                        match question.as_str() {
                            "/sessions" | "/session" | "/list" | "/resume" | "/continue" => {
                                if self.managed_commands {
                                    UiAction::OpenSessions
                                } else {
                                    UiAction::Submit(question)
                                }
                            }
                            "/new" | "/clear" if self.managed_commands => UiAction::NewConversation,
                            command if self.managed_commands && command.starts_with('/') => {
                                self.status = format!("unknown local command: {command}");
                                UiAction::Continue
                            }
                            _ => UiAction::Submit(question),
                        }
                    }
                }
                KeyCode::Backspace => {
                    self.input.pop();
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                KeyCode::Esc => {
                    if !self.slash_suggestions().is_empty() && !self.slash_completion_hidden {
                        self.slash_completion_hidden = true;
                    } else {
                        self.input.clear();
                        self.reset_slash_completion();
                    }
                    UiAction::Continue
                }
                KeyCode::Up if !self.slash_suggestions().is_empty() => {
                    self.slash_selection = self.slash_selection.saturating_sub(1);
                    UiAction::Continue
                }
                KeyCode::Down if !self.slash_suggestions().is_empty() => {
                    self.slash_selection = (self.slash_selection + 1)
                        .min(self.slash_suggestions().len().saturating_sub(1));
                    UiAction::Continue
                }
                KeyCode::Char(character)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    self.input.push(character);
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                _ => UiAction::Continue,
            },
            Focus::Conversation => {
                match key.code {
                    KeyCode::Up => {
                        self.conversation_scroll = self.conversation_scroll.saturating_sub(1)
                    }
                    KeyCode::Down => {
                        self.conversation_scroll = self.conversation_scroll.saturating_add(1)
                    }
                    KeyCode::PageUp => {
                        self.conversation_scroll = self.conversation_scroll.saturating_sub(10)
                    }
                    KeyCode::PageDown => {
                        self.conversation_scroll = self.conversation_scroll.saturating_add(10)
                    }
                    _ => {}
                }
                UiAction::Continue
            }
            Focus::Timeline => {
                match key.code {
                    KeyCode::Up => self.select_previous_timeline(),
                    KeyCode::Down => self.select_next_timeline(),
                    KeyCode::Enter => {
                        self.detail_expanded = !self.detail_expanded;
                        self.detail_scroll = 0;
                    }
                    KeyCode::PageUp => self.detail_scroll = self.detail_scroll.saturating_sub(10),
                    KeyCode::PageDown => self.detail_scroll = self.detail_scroll.saturating_add(10),
                    _ => {}
                }
                UiAction::Continue
            }
            Focus::Input => UiAction::Continue,
        }
    }

    fn slash_suggestions(&self) -> Vec<&'static SlashCommand> {
        if !self.managed_commands
            || self.running
            || self.focus != Focus::Input
            || self.slash_completion_hidden
            || !self.input.starts_with('/')
            || self.input.contains(char::is_whitespace)
        {
            return Vec::new();
        }
        let mut suggestions = SLASH_COMMANDS
            .iter()
            .filter(|command| command.name.starts_with(&self.input))
            .collect::<Vec<_>>();
        suggestions.sort_by_key(|command| command.name != self.input);
        suggestions
    }

    fn reset_slash_completion(&mut self) {
        self.slash_selection = 0;
        self.slash_completion_hidden = false;
    }

    fn open_sessions(&mut self, items: Vec<SessionListItem>) {
        self.sessions = Some(SessionPopup {
            items,
            selected: 0,
            delete_armed: false,
        });
    }

    fn handle_session_key(&mut self, key: KeyEvent) -> UiAction {
        let popup = self.sessions.as_mut().expect("session popup is open");
        match key.code {
            KeyCode::Esc if popup.delete_armed => {
                popup.delete_armed = false;
                self.status = "delete cancelled".to_owned();
                UiAction::Continue
            }
            KeyCode::Esc => {
                self.sessions = None;
                UiAction::Continue
            }
            KeyCode::Up => {
                popup.selected = popup.selected.saturating_sub(1);
                popup.delete_armed = false;
                UiAction::Continue
            }
            KeyCode::Down => {
                if !popup.items.is_empty() {
                    popup.selected = (popup.selected + 1).min(popup.items.len() - 1);
                }
                popup.delete_armed = false;
                UiAction::Continue
            }
            KeyCode::Enter => {
                let Some(item) = popup.items.get(popup.selected) else {
                    return UiAction::Continue;
                };
                if item.current {
                    self.status = "that conversation is already active".to_owned();
                    self.sessions = None;
                    UiAction::Continue
                } else if !item.available {
                    self.status =
                        "that conversation cannot be resumed; it may still be deleted".to_owned();
                    UiAction::Continue
                } else {
                    UiAction::SwitchConversation(item.path.clone())
                }
            }
            KeyCode::Char('d') => {
                let Some(item) = popup.items.get(popup.selected) else {
                    return UiAction::Continue;
                };
                if item.current {
                    self.status = "cannot delete the active conversation".to_owned();
                    popup.delete_armed = false;
                    UiAction::Continue
                } else if popup.delete_armed {
                    UiAction::DeleteConversation(item.path.clone())
                } else {
                    popup.delete_armed = true;
                    self.status = "press d again to confirm deletion; Esc cancels".to_owned();
                    UiAction::Continue
                }
            }
            _ => UiAction::Continue,
        }
    }

    fn begin_turn(&mut self, question: String) {
        self.conversation.push(format!("You\n{question}"));
        self.running = true;
        self.status = "running".to_owned();
    }

    fn finish_turn(&mut self, result: Result<codebase_agent::FinalAnswer, TurnError>) {
        match result {
            Ok(answer) => {
                self.conversation
                    .push(format!("Agent\n{}", answer.content()));
                self.status = "completed; enter another question".to_owned();
            }
            Err(error) => {
                self.conversation
                    .push(format!("Error\n{}", user_error(&error)));
                self.status = "failed; enter another question or inspect the timeline".to_owned();
            }
        }
        self.running = false;
        self.focus = Focus::Input;
    }

    fn observe(&mut self, observation: RunObservation) {
        match observation {
            RunObservation::Trace(record) => {
                let call_id = trace_call_id(record.event());
                self.timeline.push(TimelineItem {
                    label: format_trace(&record),
                    call_id,
                });
                self.selected_timeline = Some(self.timeline.len() - 1);
            }
            RunObservation::ToolInvocation {
                call_id,
                tool_name,
                arguments,
                ..
            } => {
                let detail = self.details.entry(call_id.value()).or_default();
                detail.tool_name = tool_name;
                detail.arguments = Some(arguments);
            }
            RunObservation::ToolOutput {
                call_id,
                content,
                is_error,
                ..
            } => {
                let detail = self.details.entry(call_id.value()).or_default();
                detail.output = Some(content);
                detail.is_error = is_error;
            }
        }
    }

    fn select_previous_timeline(&mut self) {
        self.selected_timeline = self
            .selected_timeline
            .map(|selected| selected.saturating_sub(1));
        self.detail_expanded = false;
        self.detail_scroll = 0;
    }

    fn select_next_timeline(&mut self) {
        if self.timeline.is_empty() {
            return;
        }
        self.selected_timeline = Some(
            self.selected_timeline
                .map(|selected| (selected + 1).min(self.timeline.len() - 1))
                .unwrap_or(0),
        );
        self.detail_expanded = false;
        self.detail_scroll = 0;
    }

    fn selected_detail(&self) -> Option<&ToolDetail> {
        let call_id = self
            .selected_timeline
            .and_then(|selected| self.timeline.get(selected))?
            .call_id?;
        self.details.get(&call_id)
    }
}

fn draw(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(12),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(frame.area());
    draw_header(frame, sections[0], state);
    draw_body(frame, sections[1], state);
    draw_input(frame, sections[2], state);
    draw_help(frame, sections[3], state);
    if state.sessions.is_some() {
        draw_sessions(frame, state);
    } else {
        draw_slash_suggestions(frame, sections[2], state);
    }
}

fn draw_slash_suggestions(frame: &mut ratatui::Frame<'_>, input_area: Rect, state: &TuiState) {
    let suggestions = state.slash_suggestions();
    if suggestions.is_empty() {
        return;
    }
    let height = (suggestions.len() as u16 + 2).min(9).min(input_area.y);
    if height < 3 {
        return;
    }
    let width = input_area.width.min(52);
    let area = Rect::new(
        input_area.x,
        input_area.y.saturating_sub(height),
        width,
        height,
    );
    let items = suggestions
        .iter()
        .map(|command| ListItem::new(format!("{:<12} {}", command.name, command.description)))
        .collect::<Vec<_>>();
    let mut list_state = ListState::default().with_selected(Some(
        state
            .slash_selection
            .min(suggestions.len().saturating_sub(1)),
    ));
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(
        List::new(items)
            .block(Block::default().borders(Borders::ALL).title(" Commands "))
            .highlight_symbol("> ")
            .highlight_style(Style::default().add_modifier(Modifier::BOLD)),
        area,
        &mut list_state,
    );
}

fn draw_sessions(frame: &mut ratatui::Frame<'_>, state: &TuiState) {
    let popup = state.sessions.as_ref().expect("session popup is open");
    let area = centered_rect(70, 70, frame.area());
    let items = popup
        .items
        .iter()
        .map(|item| {
            let suffix = if item.current {
                " (active)"
            } else if !item.available {
                " (unavailable)"
            } else {
                ""
            };
            ListItem::new(format!("{}{}", item.label, suffix))
        })
        .collect::<Vec<_>>();
    let title = if popup.delete_armed {
        " Conversations · press d again to delete "
    } else {
        " Conversations · Up/Down · Enter switch · d delete · Esc close "
    };
    let mut list_state =
        ListState::default().with_selected((!popup.items.is_empty()).then_some(popup.selected));
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(
        List::new(items)
            .block(Block::default().borders(Borders::ALL).title(title))
            .highlight_symbol("> ")
            .highlight_style(Style::default().add_modifier(Modifier::BOLD)),
        area,
        &mut list_state,
    );
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Percentage((100 - percent_y) / 2),
        Constraint::Percentage(percent_y),
        Constraint::Percentage((100 - percent_y) / 2),
    ])
    .split(area);
    Layout::horizontal([
        Constraint::Percentage((100 - percent_x) / 2),
        Constraint::Percentage(percent_x),
        Constraint::Percentage((100 - percent_x) / 2),
    ])
    .split(vertical[1])[1]
}

fn draw_header(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let title = format!(
        " CodebaseAgent | {} | {} ",
        state.status, state.repository_root
    );
    let identity = format!("thread={}  session={}", state.thread_id, state.session_id);
    frame.render_widget(
        Paragraph::new(identity)
            .block(Block::default().borders(Borders::ALL).title(title))
            .style(Style::default().fg(Color::Cyan)),
        area,
    );
}

fn draw_body(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(area);
    let conversation_style = focused_border(state.focus == Focus::Conversation);
    let conversation = state.conversation.join("\n\n");
    let wrapped_conversation = wrap_conversation(&conversation, columns[0].width.saturating_sub(2));
    let scrollbar_metrics =
        conversation_scrollbar_metrics(&conversation, columns[0], state.conversation_scroll);
    state.conversation_scroll = scrollbar_metrics
        .map(|metrics| metrics.position as u16)
        .unwrap_or(0);
    frame.render_widget(
        Paragraph::new(wrapped_conversation.join("\n"))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(conversation_style)
                    .title(" Conversation "),
            )
            .scroll((state.conversation_scroll, 0)),
        columns[0],
    );
    if let Some(metrics) = scrollbar_metrics {
        let mut scrollbar_state = ScrollbarState::new(metrics.content_lines)
            .position(metrics.position)
            .viewport_content_length(metrics.viewport_lines);
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None),
            columns[0].inner(Margin {
                vertical: 1,
                horizontal: 0,
            }),
            &mut scrollbar_state,
        );
    }

    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(columns[1]);
    let items = state
        .timeline
        .iter()
        .map(|item| ListItem::new(item.label.as_str()))
        .collect::<Vec<_>>();
    let mut list_state = ListState::default().with_selected(state.selected_timeline);
    frame.render_stateful_widget(
        List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(focused_border(state.focus == Focus::Timeline))
                    .title(" Live timeline "),
            )
            .highlight_symbol("› ")
            .highlight_style(Style::default().add_modifier(Modifier::BOLD)),
        right[0],
        &mut list_state,
    );

    let details = if !state.detail_expanded {
        "Select a tool event and press Enter to expand its local details.".to_owned()
    } else if let Some(detail) = state.selected_detail() {
        format!(
            "tool: {}\narguments:\n{}\n\noutput{}:\n{}",
            detail.tool_name,
            detail.arguments.as_deref().unwrap_or("<pending>"),
            if detail.is_error { " (error)" } else { "" },
            detail.output.as_deref().unwrap_or("<pending>")
        )
    } else {
        "The selected event has no tool body.".to_owned()
    };
    frame.render_widget(
        Paragraph::new(details)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Local detail "),
            )
            .scroll((state.detail_scroll, 0))
            .wrap(Wrap { trim: false }),
        right[1],
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ConversationScrollbarMetrics {
    content_lines: usize,
    viewport_lines: usize,
    max_scroll: usize,
    position: usize,
}

fn conversation_scrollbar_metrics(
    content: &str,
    area: Rect,
    requested_position: u16,
) -> Option<ConversationScrollbarMetrics> {
    let content_width = area.width.saturating_sub(2);
    let viewport_lines = area.height.saturating_sub(2) as usize;
    if content_width == 0 || viewport_lines == 0 {
        return None;
    }
    let content_lines = wrap_conversation(content, content_width).len();
    if content_lines <= viewport_lines {
        return None;
    }
    let max_scroll = content_lines - viewport_lines;
    Some(ConversationScrollbarMetrics {
        content_lines,
        viewport_lines,
        max_scroll,
        position: usize::from(requested_position).min(max_scroll),
    })
}

fn wrap_conversation(content: &str, width: u16) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let width = usize::from(width);
    let mut wrapped = Vec::new();
    for logical_line in content.split('\n') {
        if logical_line.is_empty() {
            wrapped.push(String::new());
            continue;
        }
        let mut line = String::new();
        let mut line_width = 0usize;
        for character in logical_line.chars() {
            let character_width = UnicodeWidthChar::width(character).unwrap_or(0);
            if !line.is_empty() && line_width.saturating_add(character_width) > width {
                wrapped.push(line);
                line = String::new();
                line_width = 0;
            }
            line.push(character);
            line_width = line_width.saturating_add(character_width);
        }
        wrapped.push(line);
    }
    wrapped
}

fn draw_input(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let text = if state.running {
        "Turn is running; input will reopen at its terminal event."
    } else {
        state.input.as_str()
    };
    frame.render_widget(
        Paragraph::new(text).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(focused_border(state.focus == Focus::Input))
                .title(" Question "),
        ),
        area,
    );
    if !state.running && state.focus == Focus::Input {
        let width = area.width.saturating_sub(2);
        let cursor_offset = state.input.chars().count().min(width as usize) as u16;
        frame.set_cursor_position((area.x + 1 + cursor_offset, area.y + 1));
    }
}

fn draw_help(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let mode = if !state.slash_suggestions().is_empty() {
        "Up/Down commands · Enter fill · Esc close"
    } else {
        match state.focus {
            Focus::Input => "type · Enter submit · Esc clear",
            Focus::Conversation => "Up/Down/Page scroll conversation",
            Focus::Timeline => "Up/Down select · Enter details · Page scroll details",
        }
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Tab", Style::default().fg(Color::Yellow)),
            Span::raw(" switch · "),
            Span::styled("Ctrl+Q", Style::default().fg(Color::Yellow)),
            Span::raw(format!(" exit when idle · {mode}")),
        ])),
        area,
    );
}

fn focused_border(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

fn trace_call_id(event: &TraceEvent) -> Option<u64> {
    match event {
        TraceEvent::CallIdAllocated { call_id, .. }
        | TraceEvent::CallRecorded { call_id }
        | TraceEvent::ToolStarted { call_id, .. }
        | TraceEvent::ToolFinished { call_id, .. }
        | TraceEvent::OutputRecorded { call_id } => Some(call_id.value()),
        _ => None,
    }
}

fn format_trace(record: &codebase_agent::TraceRecord) -> String {
    let scope = match record.step_id() {
        Some(step_id) => format!("T{} S{}", record.turn_id().value(), step_id.value()),
        None => format!("T{}", record.turn_id().value()),
    };
    let event = match record.event() {
        TraceEvent::TurnStarted => "turn started".to_owned(),
        TraceEvent::ModelRequested { history_len } => {
            format!("model requested · history {history_len}")
        }
        TraceEvent::ModelWaitThresholdReached { threshold_millis } => {
            format!("model still running · {threshold_millis} ms")
        }
        TraceEvent::ModelReturnedToolCalls { count } => {
            format!("model returned {count} tool call(s)")
        }
        TraceEvent::ModelReturnedFinalAnswer => "model returned final answer".to_owned(),
        TraceEvent::ModelFailed { kind, reason } => {
            format!(
                "model failed · {kind:?}{}",
                reason
                    .map(|value| format!("/{value:?}"))
                    .unwrap_or_default()
            )
        }
        TraceEvent::ModelRequestLimitReached { limit, used } => {
            format!("model request limit · {used}/{limit}")
        }
        TraceEvent::ToolCallLimitReached {
            limit,
            used,
            requested,
        } => {
            format!("tool limit · used {used}/{limit}, requested {requested}")
        }
        TraceEvent::ContextLimitReached {
            limit_bytes,
            actual_bytes,
        } => {
            format!("context limit · {actual_bytes}/{limit_bytes} bytes")
        }
        TraceEvent::CallIdAllocated { call_id, .. } => {
            format!("call {} allocated", call_id.value())
        }
        TraceEvent::CallRecorded { call_id } => format!("call {} recorded", call_id.value()),
        TraceEvent::ToolStarted { call_id, tool_name } => {
            format!("{} · call {} started", tool_name, call_id.value())
        }
        TraceEvent::ToolFinished { call_id, outcome } => {
            format!("call {} finished · {outcome:?}", call_id.value())
        }
        TraceEvent::OutputRecorded { call_id } => {
            format!("call {} output recorded", call_id.value())
        }
        TraceEvent::HistoryRejected { operation, error } => {
            format!("history rejected · {operation:?}/{error:?}")
        }
        TraceEvent::TurnCompleted => "turn completed".to_owned(),
        TraceEvent::TurnFailed { kind } => format!("turn failed · {kind:?}"),
    };
    format!("#{:03} {scope} · {event}", record.event_sequence().value())
}

fn format_recovery_event(event: &ThreadRecoveryEvent) -> String {
    match event {
        ThreadRecoveryEvent::TailBytesDiscarded { bytes } => {
            format!("recovery · discarded {bytes} tail bytes")
        }
        ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
            interrupted_turn_id,
            call_id,
            ..
        } => format!("recovery · turn {interrupted_turn_id} call {call_id} outcome unknown"),
        ThreadRecoveryEvent::InterruptedRecorded {
            interrupted_turn_id,
            ..
        } => format!("recovery · turn {interrupted_turn_id} interrupted"),
    }
}

fn user_error(error: &TurnError) -> String {
    match error {
        TurnError::Model { kind, .. } => format!("model failed: {kind:?}"),
        TurnError::History(_) => "internal history consistency failure".to_owned(),
        TurnError::ModelRequestLimitExceeded { limit, .. } => {
            format!("model request limit exceeded: {limit}")
        }
        TurnError::ToolCallLimitExceeded { limit, .. } => {
            format!("tool call limit exceeded: {limit}")
        }
        TurnError::ContextLimitExceeded {
            limit_bytes,
            actual_bytes,
        } => format!("context limit exceeded: {actual_bytes} bytes exceeds {limit_bytes}"),
        TurnError::ThreadStore(_) => "thread persistence failure".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::layout::Rect;

    use super::{
        Focus, SessionListItem, TimelineItem, ToolDetail, TuiMetadata, TuiState, UiAction,
        conversation_scrollbar_metrics, draw, draw_body,
    };

    fn state() -> TuiState {
        TuiState::new(TuiMetadata {
            thread_id: "thread".to_owned(),
            session_id: "session".to_owned(),
            repository_root: "repo".to_owned(),
            restored_history_entries: None,
            recovery_events: Vec::new(),
            initial_question: None,
            initial_status: None,
        })
    }

    #[test]
    fn input_submits_only_when_idle_and_ctrl_q_exits_only_when_idle() {
        let mut state = state();
        state.input = "question".to_owned();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Submit(question) if question == "question"
        ));

        state.begin_turn("question".to_owned());
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            UiAction::Continue
        ));
        state.running = false;
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            UiAction::Exit
        ));
    }

    #[test]
    fn tool_body_stays_collapsed_until_the_selected_trace_is_expanded() {
        let mut state = state();
        let call_id = 7;
        state.details.insert(
            call_id,
            ToolDetail {
                tool_name: "read_file".to_owned(),
                arguments: Some("private arguments".to_owned()),
                output: Some("private output".to_owned()),
                is_error: false,
            },
        );
        state.timeline.push(TimelineItem {
            label: "tool finished".to_owned(),
            call_id: Some(call_id),
        });
        state.selected_timeline = Some(0);

        assert!(!state.detail_expanded);
        state.focus = Focus::Timeline;
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(state.detail_expanded);
        assert_eq!(
            state.selected_detail().unwrap().arguments.as_deref(),
            Some("private arguments")
        );
    }

    #[test]
    fn recovery_events_are_visible_before_new_turn_events() {
        let state = TuiState::new(TuiMetadata {
            thread_id: "thread".to_owned(),
            session_id: "new-session".to_owned(),
            repository_root: "repo".to_owned(),
            restored_history_entries: Some(6),
            recovery_events: vec![codebase_agent::ThreadRecoveryEvent::InterruptedRecorded {
                interrupted_session_id: "old-session".to_owned(),
                interrupted_turn_id: 3,
            }],
            initial_question: None,
            initial_status: None,
        });

        assert!(state.timeline[0].label.contains("recovery"));
        assert!(state.timeline[0].label.contains("turn 3"));
        assert!(state.conversation[0].contains("6 model-visible history entries"));
        assert!(state.conversation[0].contains("new-session"));
    }

    #[test]
    fn conversation_scrollbar_appears_only_when_wrapped_content_overflows() {
        let area = Rect::new(0, 0, 30, 8);

        assert!(conversation_scrollbar_metrics("short", area, 0).is_none());

        let long_conversation = (0..20)
            .map(|line| format!("conversation line {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let metrics = conversation_scrollbar_metrics(&long_conversation, area, 999)
            .expect("overflowing conversation should display a scrollbar");
        assert_eq!(metrics.viewport_lines, 6);
        assert!(metrics.content_lines > metrics.viewport_lines);
        assert_eq!(metrics.position, metrics.max_scroll);
    }

    #[test]
    fn conversation_draws_a_scrollbar_thumb_only_for_overflowing_content() {
        fn has_thumb(state: &mut TuiState) -> bool {
            let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
            terminal
                .draw(|frame| draw_body(frame, frame.area(), state))
                .unwrap();
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .any(|cell| cell.symbol() == "█")
        }

        let mut short = state();
        short.conversation.push("short".to_owned());
        assert!(!has_thumb(&mut short));

        let mut long = state();
        long.conversation.push(
            (0..30)
                .map(|line| format!("conversation line {line}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        assert!(has_thumb(&mut long));
    }

    #[test]
    fn session_and_new_slash_commands_are_local_actions() {
        for command in ["/sessions", "/session", "/list", "/resume", "/continue"] {
            let mut state = state();
            state.managed_commands = true;
            state.input = command.to_owned();
            assert!(matches!(
                state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                UiAction::OpenSessions
            ));
            assert!(state.conversation.is_empty());
        }
        for command in ["/new", "/clear"] {
            let mut state = state();
            state.managed_commands = true;
            state.input = command.to_owned();
            assert!(matches!(
                state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                UiAction::NewConversation
            ));
            assert!(state.conversation.is_empty());
        }
    }

    #[test]
    fn explicit_tui_preserves_slash_prefixed_questions() {
        let mut state = state();
        state.input = "/new".to_owned();

        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Submit(question) if question == "/new"
        ));
    }

    #[test]
    fn slash_completion_filters_navigates_and_fills_before_execution() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/s".to_owned();

        assert_eq!(
            state
                .slash_suggestions()
                .iter()
                .map(|command| command.name)
                .collect::<Vec<_>>(),
            vec!["/sessions", "/session"]
        );
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert_eq!(state.input, "/session");

        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::OpenSessions
        ));
    }

    #[test]
    fn slash_completion_is_drawn_above_the_input() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/n".to_owned();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();

        terminal.draw(|frame| draw(frame, &mut state)).unwrap();

        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(rendered.contains("Commands"));
        assert!(rendered.contains("/new"));
        assert!(!rendered.contains("/sessions"));
    }

    #[test]
    fn exact_slash_command_is_the_selected_candidate() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/session".to_owned();

        assert_eq!(state.slash_suggestions()[0].name, "/session");
    }

    #[test]
    fn session_popup_switches_and_requires_two_delete_keys() {
        let mut state = state();
        state.open_sessions(vec![SessionListItem {
            path: "other.jsonl".into(),
            label: "other".to_owned(),
            available: true,
            current: false,
        }]);
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::SwitchConversation(path) if path.ends_with("other.jsonl")
        ));

        state.open_sessions(vec![SessionListItem {
            path: "other.jsonl".into(),
            label: "other".to_owned(),
            available: true,
            current: false,
        }]);
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE)),
            UiAction::DeleteConversation(path) if path.ends_with("other.jsonl")
        ));
    }

    #[test]
    fn session_popup_refuses_to_delete_the_current_thread() {
        let mut state = state();
        state.open_sessions(vec![SessionListItem {
            path: "current.jsonl".into(),
            label: "current".to_owned(),
            available: true,
            current: true,
        }]);

        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.status.contains("cannot delete the active"));
    }
}
