use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use codebase_agent::{
    Agent, Compactor, ContextTokenSource, ConversationCatalog, Model, ObservationDeliveryError,
    RestoredConversationEntry, RestoredSessionView, RunObservation, RunObserver,
    ThreadRecoveryEvent, ToolExecutor, TraceEvent, TurnCancellation, TurnError,
};
use crossterm::cursor::SetCursorStyle;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::{FutureExt, Stream, StreamExt};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Padding, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod cursor_backend;
use cursor_backend::CursorBackend;

mod theme {
    use ratatui::style::Color;
    // Neutral dark base matches the observed Windows Terminal default gutter.
    pub const BACKGROUND: Color = Color::Rgb(12, 12, 12);
    pub const PANEL: Color = Color::Rgb(18, 20, 23);
    pub const COMPOSER: Color = Color::Rgb(22, 25, 29);
    pub const LINE: Color = Color::Rgb(35, 39, 44);
    pub const TEXT: Color = Color::Rgb(214, 223, 231);
    pub const MUTED: Color = Color::Rgb(126, 139, 153);
    pub const ACCENT: Color = Color::Rgb(131, 212, 237);
    pub const SUCCESS: Color = Color::Rgb(149, 216, 186);
    pub const WARNING: Color = Color::Rgb(227, 198, 134);
    pub const ERROR: Color = Color::Rgb(238, 159, 159);
    pub const SELECTED: Color = Color::Rgb(27, 43, 53);
}

mod activity;
#[cfg(test)]
mod activity_tests;
mod config_files;
mod conversation;
mod elapsed;
use activity::{ActivityGroup, ActivityNode, GroupOutcome, RunActivity, RunPhase, ToolStatus};
mod markdown;
mod modal;
mod model_management;
mod model_selector;
mod pending_inputs;
mod provider_configuration;
mod siwc_configuration;
mod steering;
#[cfg(test)]
mod steering_integration_tests;
#[cfg(test)]
mod steering_tests;
mod timeline;
#[cfg(test)]
mod timeline_segment_tests;
use conversation::{ContentFormat, Conversation, DeliveryState, DisplayMessage};

mod content_channel;
#[cfg(test)]
mod content_tests;
pub use content_channel::{ObservationReceiver, observation_channel};

struct EventReader {
    events: UnboundedReceiver<io::Result<Event>>,
    task: tokio::task::JoinHandle<()>,
}

impl EventReader {
    fn new(active_cancellation: Arc<Mutex<Option<TurnCancellation>>>) -> Self {
        Self::from_stream(EventStream::new(), active_cancellation)
    }

    fn from_stream<S>(
        mut source: S,
        active_cancellation: Arc<Mutex<Option<TurnCancellation>>>,
    ) -> Self
    where
        S: Stream<Item = io::Result<Event>> + Unpin + Send + 'static,
    {
        let (sender, events) = unbounded();
        let task = tokio::spawn(async move {
            while let Some(event) = source.next().await {
                if let Ok(Event::Key(key)) = &event
                    && is_cancel_key(*key)
                    && let Some(cancellation) = active_cancellation.lock().unwrap().as_ref()
                {
                    cancellation.cancel();
                }
                if sender.unbounded_send(event).is_err() {
                    break;
                }
            }
        });
        Self { events, task }
    }
}

impl Drop for EventReader {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn is_cancel_key(key: KeyEvent) -> bool {
    key.kind == KeyEventKind::Press && key.code == KeyCode::Esc && key.modifiers.is_empty()
}

fn is_exit_key(key: KeyEvent) -> bool {
    key.kind == KeyEventKind::Press
        && key.code == KeyCode::Char('c')
        && key.modifiers.contains(KeyModifiers::CONTROL)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelListItem {
    pub profile_name: String,
    pub model_identity: String,
    pub current: bool,
    pub unavailable_reason: Option<String>,
}

pub struct TuiMetadata {
    pub(crate) access_context: crate::access_diagnostics::AccessContext,
    pub thread_id: String,
    pub session_id: String,
    pub repository_root: String,
    pub model_identity: String,
    pub model_presentation: Option<crate::app_config::ModelPresentation>,
    pub model_profiles: Vec<ModelListItem>,
    pub restored_session: Option<RestoredSessionView>,
    pub recovery_events: Vec<ThreadRecoveryEvent>,
    pub initial_question: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiOutcome {
    Exit,
    NewConversation,
    StartConversation(String),
    DeleteConversation(PathBuf),
    SwitchConversation(PathBuf),
    SwitchModel(String),
    SelectModel(crate::model_management::ModelChoice),
}

pub struct ManagedTuiContext {
    pub catalog: ConversationCatalog,
    pub current_path: Option<PathBuf>,
    pub model_management: Option<Arc<Mutex<crate::model_management::ModelManagement>>>,
}

#[derive(Default)]
pub struct TuiPreferences {
    observation_mode: ObservationMode,
    model_switch_view: Option<Box<TuiState>>,
    session_list_view: Option<SavedSessionList>,
    submission_error: Option<String>,
    model_selection_error: Option<String>,
    session_feedback: Option<String>,
    switched_session_popup: Option<SessionPopup>,
    selection_failure: Option<(
        crate::model_management::ModelChoice,
        crate::model_runtime::ModelSelectionError,
    )>,
}

enum SavedSessionList {
    Conversation(Box<TuiState>),
    Blank(SessionPopup),
}

impl TuiPreferences {
    pub fn submission_failed(&mut self, question: String, error: String) {
        if let Some(state) = self
            .model_switch_view
            .as_mut()
            .filter(|state| state.pending_inputs.starting())
        {
            state.fail_start_submission(&error);
        } else {
            self.restore_draft(question);
        }
        self.submission_error = Some(error);
    }
    pub fn model_selection_failed(&mut self, error: String) {
        self.model_selection_error = Some(error);
    }

    pub fn session_operation_failed(&mut self, message: String) {
        self.session_feedback = Some(message);
    }
    pub fn session_operation_finished(&mut self, warning: Option<String>) {
        self.session_feedback = warning;
    }
    pub fn conversation_switched(&mut self) {
        self.switched_session_popup = None;
    }

    pub fn selection_failed(
        &mut self,
        choice: crate::model_management::ModelChoice,
        error: crate::model_runtime::ModelSelectionError,
    ) {
        self.selection_failure = Some((choice, error));
    }
    pub fn new_selection_conversation(&mut self) {
        self.model_switch_view = None;
        self.session_list_view = None;
        self.selection_failure = None;
    }
    /// A successful current-thread deletion preserves only list navigation, never old content.
    pub fn deleted_current_conversation(&mut self) {
        self.model_switch_view = None;
        self.selection_failure = None;
        self.session_list_view = self.session_list_view.take().and_then(|saved| match saved {
            SavedSessionList::Conversation(mut state) => {
                state.sessions.take().map(SavedSessionList::Blank)
            }
            SavedSessionList::Blank(popup) => Some(SavedSessionList::Blank(popup)),
        });
    }

    pub fn restore_draft(&mut self, question: String) {
        if let Some(state) = self.model_switch_view.as_mut() {
            state.input = question.into();
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SlashCommand {
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
}
impl SlashCommand {
    fn accepts(&self, input: &str) -> bool {
        self.name == input || self.aliases.contains(&input)
    }
    fn matches_prefix(&self, input: &str) -> bool {
        self.name.starts_with(input) || self.aliases.iter().any(|alias| alias.starts_with(input))
    }
    fn description_for(&self, input: &str) -> String {
        if self.aliases.contains(&input) || !self.name.starts_with(input) {
            if let Some(alias) = self.aliases.iter().find(|alias| alias.starts_with(input)) {
                return format!("别名 {alias} · {}", self.description);
            }
        }
        self.description.to_owned()
    }
}
const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: "/sessions",
        aliases: &["/session", "/list", "/resume", "/continue"],
        description: "查看并切换当前仓库的会话",
    },
    SlashCommand {
        name: "/new",
        aliases: &["/clear"],
        description: "新建空白会话，保留历史记录",
    },
    SlashCommand {
        name: "/models",
        aliases: &["/model"],
        description: "选择模型配置（F4），保留当前会话",
    },
    SlashCommand {
        name: "/configure",
        aliases: &[],
        description: "配置接入 · 发现模型 · 测试与启动默认",
    },
];

pub async fn run<M, T, C>(
    agent: Agent<M, T, C>,
    observations: ObservationReceiver,
    metadata: TuiMetadata,
    managed: Option<ManagedTuiContext>,
) -> Result<TuiOutcome, String>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    run_with_preferences(
        agent,
        observations,
        metadata,
        managed,
        &mut TuiPreferences::default(),
    )
    .await
}

pub async fn run_with_preferences<M, T, C>(
    agent: Agent<M, T, C>,
    observations: ObservationReceiver,
    metadata: TuiMetadata,
    managed: Option<ManagedTuiContext>,
    preferences: &mut TuiPreferences,
) -> Result<TuiOutcome, String>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    let mut host = TerminalHost::new()?;
    let result = host
        .run_agent(agent, observations, metadata, managed, preferences)
        .await;
    host.finish(result)
}

/// Owns the terminal for the application, independently of individual Agent lifetimes.
pub struct TerminalHost {
    terminal: TuiTerminal,
    search_cursor: bool,
    restored: bool,
}
impl TerminalHost {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            terminal: initialize_terminal()?,
            search_cursor: false,
            restored: false,
        })
    }
    pub async fn run_agent<M, T, C>(
        &mut self,
        mut agent: Agent<M, T, C>,
        mut observations: ObservationReceiver,
        metadata: TuiMetadata,
        managed: Option<ManagedTuiContext>,
        preferences: &mut TuiPreferences,
    ) -> Result<TuiOutcome, String>
    where
        M: Model + Send,
        T: ToolExecutor,
        C: Compactor,
    {
        run_loop(
            &mut self.terminal,
            &mut agent,
            &mut observations,
            metadata,
            managed.as_ref(),
            preferences,
            &mut self.search_cursor,
        )
        .await
    }
    pub async fn run_blank(
        &mut self,
        metadata: TuiMetadata,
        managed: ManagedTuiContext,
        preferences: &mut TuiPreferences,
    ) -> Result<TuiOutcome, String> {
        run_blank_loop(
            &mut self.terminal,
            metadata,
            &managed,
            preferences,
            &mut self.search_cursor,
        )
        .await
    }
    pub fn finish<T>(mut self, result: Result<T, String>) -> Result<T, String> {
        self.restored = true;
        restore_terminal(&mut self.terminal, result)
    }
}
impl Drop for TerminalHost {
    fn drop(&mut self) {
        if !self.restored {
            let _ = restore_terminal(&mut self.terminal, Ok(()));
        }
    }
}

async fn run_loop<M, T, C>(
    terminal: &mut TuiTerminal,
    agent: &mut Agent<M, T, C>,
    observations: &mut ObservationReceiver,
    mut metadata: TuiMetadata,
    managed: Option<&ManagedTuiContext>,
    preferences: &mut TuiPreferences,
    search_cursor: &mut bool,
) -> Result<TuiOutcome, String>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    let mut initial_question = metadata.initial_question.take();
    let mut state = TuiState::with_preferences(metadata, preferences);
    state.steering_enabled = true;
    state.managed_commands = managed.is_some();
    state.management_available = managed.is_some_and(|context| context.model_management.is_some());
    let active_cancellation = Arc::new(Mutex::new(None));
    let mut input = EventReader::new(active_cancellation.clone());
    let mut activity_tick = tokio::time::interval(Duration::from_millis(50));
    activity_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut configuration_tick = tokio::time::interval(Duration::from_millis(750));
    configuration_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    refresh_configuration(&mut state, managed, false);
    if state.sessions.is_some() {
        refresh_sessions(&mut state, managed);
    }

    loop {
        update_search_cursor(terminal, &state, search_cursor);
        draw_terminal(terminal, &mut state)?;
        let queued_start = state.next_queued_start();
        let action = if let Some(input) = &queued_start {
            UiAction::Submit(input.content().to_owned())
        } else if let Some(question) = initial_question.take() {
            UiAction::Submit(question)
        } else {
            tokio::select! {
                event = input.events.next() => {
                    let event = event.ok_or_else(|| "terminal event stream closed".to_owned())?.map_err(|error| format!("terminal input failed: {error}"))?;
                    state.handle_event_with_preferences(event, preferences)
                }
                _ = configuration_tick.tick() => { refresh_configuration(&mut state, managed, true); UiAction::Continue }
            }
        };
        match action {
            UiAction::Continue => {}
            UiAction::Exit => return Ok(TuiOutcome::Exit),
            UiAction::NewConversation => return Ok(TuiOutcome::NewConversation),
            UiAction::SwitchConversation(path) => {
                preferences.switched_session_popup = state.sessions.take();
                return Ok(TuiOutcome::SwitchConversation(path));
            }
            UiAction::SwitchModel(profile) => {
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SwitchModel(profile));
            }

            UiAction::SelectModel(choice) => {
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SelectModel(choice));
            }
            UiAction::OpenManagement => open_management(&mut state, managed),
            UiAction::OpenConfiguration => open_configuration(&mut state, managed),
            UiAction::Management(command) => execute_management(&mut state, managed, command),
            UiAction::OpenSessions => refresh_sessions(&mut state, managed),
            UiAction::RenameConversation { path, title } => {
                rename_session(&mut state, managed, &path, &title)
            }
            UiAction::DeleteConversation(path) => {
                preferences.session_list_view =
                    Some(SavedSessionList::Conversation(Box::new(state)));
                return Ok(TuiOutcome::DeleteConversation(path));
            }
            UiAction::Submit(question) => {
                if let Some(controller) =
                    managed.and_then(|context| context.model_management.as_ref())
                {
                    let mut controller = controller.lock().unwrap();
                    controller.poll();
                    if let Err(error) = controller.can_submit() {
                        if state.pending_inputs.starting() {
                            state.fail_start_submission(&error);
                        } else if let Some(input) = queued_start {
                            state.pending_inputs.register_pending(input.clone(), 0);
                            state.pending_inputs.reject(input.id(), error.clone());
                        } else {
                            state.input = question.into();
                        }
                        state.input_feedback = Some(ComposerFeedback::Submission(error));
                        continue;
                    }
                }
                let steering_input = if state.steering_enabled {
                    let input = queued_start
                        .or_else(|| state.pending_inputs.starting_input().cloned())
                        .unwrap_or_else(|| {
                            state
                                .pending_inputs
                                .create(question.clone())
                                .expect("nonempty submission")
                        });
                    Some(input)
                } else {
                    None
                };
                if let Some(input) = &steering_input {
                    state.begin_input_turn(input);
                } else {
                    state.begin_turn(question.clone());
                }
                let cancellation = TurnCancellation::new();
                *active_cancellation.lock().unwrap() = Some(cancellation.clone());
                let input_handle = agent.turn_input_handle();
                let mut turn = Box::pin(async {
                    if let Some(input) = steering_input {
                        agent.run_turn_with_steering(input, &cancellation).await
                    } else {
                        agent
                            .run_turn_with_cancellation(question, &cancellation)
                            .await
                    }
                });
                loop {
                    // Bound each ready batch so input and completion remain eligible
                    // in the select below; every observation still reaches the timeline.
                    drain_ready_observations(&mut state, observations, 128);
                    state.observe_cancellation(&cancellation);
                    draw_terminal(terminal, &mut state)?;
                    tokio::select! {
                        _ = activity_tick.tick(), if state.activity_animation_visible() => {}
                        _ = configuration_tick.tick() => { refresh_configuration(&mut state, managed, true); }
                        observation = observations.next() => {
                            if let Some(observation) = observation {
                                state.observe(observation);
                            }
                        }
                        event = input.events.next() => {
                            let event = event
                                .ok_or_else(|| "terminal event stream closed".to_owned())?
                                .map_err(|error| format!("terminal input failed: {error}"))?;
                            if matches!(&event, Event::Key(key) if is_exit_key(*key)) {
                                return Ok(TuiOutcome::Exit);
                            }
                            if matches!(&event, Event::Key(key) if is_cancel_key(*key)) {
                                state.observe_cancellation(&cancellation);
                            }
                            if let UiAction::Submit(content) = state.handle_event_with_preferences(event, preferences)
                                && state.steering_enabled {
                                state.submit_steer(&input_handle, content);
                            }
                        }
                        result = &mut turn => {
                            *active_cancellation.lock().unwrap() = None;
                            while let Some(Some(observation)) = observations.next().now_or_never() {
                                state.observe(observation);
                            }
                            if cancellation.is_cancelled() {
                                state.activity.cancellation_requested = true;
                            }
                            // EventReader signals cancellation before forwarding Esc.
                            // Consume that buffered key while still running, so it cannot
                            // clear a draft restored by finish_turn in the idle loop.
                            while let Some(Some(event)) = input.events.next().now_or_never() {
                                let event = event.map_err(|error| format!("terminal input failed: {error}"))?;
                                if matches!(&event, Event::Key(key) if is_exit_key(*key)) {
                                    return Ok(TuiOutcome::Exit);
                                }
                                if let UiAction::Submit(content) = state.handle_event_with_preferences(event, preferences)
                                    && state.steering_enabled {
                                    state.submit_steer(&input_handle, content);
                                }
                            }
                            state.finish_turn(result);
                            refresh_configuration(&mut state, managed, false);
                            break;
                        }
                    }
                }
            }
        }
    }
}

fn drain_ready_observations<R: futures::Stream<Item = RunObservation> + Unpin>(
    state: &mut TuiState,
    observations: &mut R,
    limit: usize,
) -> usize {
    let mut consumed = 0;
    while consumed < limit {
        let Some(Some(observation)) = observations.next().now_or_never() else {
            break;
        };
        state.observe(observation);
        consumed += 1;
    }
    consumed
}

type TuiTerminal = Terminal<CursorBackend<CrosstermBackend<io::Stdout>>>;

fn draw_terminal(terminal: &mut TuiTerminal, state: &mut TuiState) -> Result<(), String> {
    // Hide throughout the diff; the backend defers Show until MoveTo succeeds.
    terminal
        .hide_cursor()
        .map_err(|error| format!("failed to hide cursor for draw: {error}"))?;
    terminal.backend_mut().begin_draw();
    let result = terminal
        .draw(|frame| draw(frame, state))
        .map(|_| ())
        .map_err(|error| format!("terminal draw failed: {error}"));
    terminal.backend_mut().end_draw();
    result
}

fn update_search_cursor(terminal: &mut TuiTerminal, state: &TuiState, active: &mut bool) {
    let desired = state
        .management
        .as_ref()
        .is_some_and(model_management::ManagementState::search_focused)
        || state
            .sessions
            .as_ref()
            .is_some_and(|popup| !popup.delete_armed);
    if desired != *active {
        // Cursor styling is optional on legacy terminals; editing still uses the native cursor.
        let style = if desired {
            SetCursorStyle::BlinkingBar
        } else {
            SetCursorStyle::DefaultUserShape
        };
        let _ = execute!(terminal.backend_mut(), style);
        *active = desired;
    }
}

fn initialize_terminal() -> Result<TuiTerminal, String> {
    enable_raw_mode().map_err(|error| format!("failed to enable terminal raw mode: {error}"))?;
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, EnterAlternateScreen, EnableMouseCapture) {
        let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        return Err(format!("failed to enter terminal screen: {error}"));
    }
    // Some Windows backends explicitly return Unsupported. Paste support is optional.
    let _ = execute!(stdout, EnableBracketedPaste);
    Terminal::new(CursorBackend::new(CrosstermBackend::new(stdout))).map_err(|error| {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste);
        let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        format!("failed to initialize terminal: {error}")
    })
}

fn restore_terminal<T>(terminal: &mut TuiTerminal, result: Result<T, String>) -> Result<T, String> {
    // Cleanup also runs during unwinding, possibly before draw_terminal resets its scope.
    terminal.backend_mut().end_draw();
    let _ = execute!(
        terminal.backend_mut(),
        DisableBracketedPaste,
        SetCursorStyle::DefaultUserShape
    );
    let screen_result = execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        LeaveAlternateScreen
    );
    let raw_mode_result = disable_raw_mode();
    let cursor_result = terminal.show_cursor();
    result.and_then(|outcome| {
        screen_result.map_err(|error| format!("failed to leave terminal screen: {error}"))?;
        raw_mode_result.map_err(|error| format!("failed to restore terminal: {error}"))?;
        cursor_result.map_err(|error| format!("failed to show cursor: {error}"))?;
        Ok(outcome)
    })
}

async fn run_blank_loop(
    terminal: &mut TuiTerminal,
    metadata: TuiMetadata,
    managed: &ManagedTuiContext,
    preferences: &mut TuiPreferences,
    search_cursor: &mut bool,
) -> Result<TuiOutcome, String> {
    let mut state = TuiState::with_preferences(metadata, preferences);
    state.managed_commands = true;
    state.management_available = managed.model_management.is_some();
    let mut events = EventStream::new();
    let mut configuration_tick = tokio::time::interval(Duration::from_millis(750));
    configuration_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    refresh_configuration(&mut state, Some(managed), false);
    if state.sessions.is_some() {
        refresh_sessions(&mut state, Some(managed));
    }
    loop {
        update_search_cursor(terminal, &state, search_cursor);
        draw_terminal(terminal, &mut state)?;
        let event = tokio::select! {
            event = events.next() => event.ok_or_else(|| "terminal event stream closed".to_owned())?.map_err(|error| format!("terminal input failed: {error}"))?,
            _ = configuration_tick.tick() => { refresh_configuration(&mut state, Some(managed), true); continue; }
        };
        match state.handle_event_with_preferences(event, preferences) {
            UiAction::Continue => {}
            UiAction::NewConversation => return Ok(TuiOutcome::NewConversation),
            UiAction::Exit => return Ok(TuiOutcome::Exit),
            UiAction::Submit(question) => {
                if let Some(controller) = managed.model_management.as_ref() {
                    let mut controller = controller.lock().unwrap();
                    controller.poll();
                    if let Err(error) = controller.can_submit() {
                        state.input = question.into();
                        state.input_feedback = Some(ComposerFeedback::Submission(error));
                        continue;
                    }
                }
                state.steering_enabled = true;
                let input = state
                    .pending_inputs
                    .create(question.clone())
                    .expect("nonempty submission");
                state.begin_input_turn(&input);
                draw_terminal(terminal, &mut state)?;
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::StartConversation(question));
            }
            UiAction::SwitchConversation(path) => {
                preferences.switched_session_popup = state.sessions.take();
                return Ok(TuiOutcome::SwitchConversation(path));
            }
            UiAction::SwitchModel(profile) => {
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SwitchModel(profile));
            }

            UiAction::SelectModel(choice) => {
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SelectModel(choice));
            }
            UiAction::OpenManagement => open_management(&mut state, Some(managed)),
            UiAction::OpenConfiguration => open_configuration(&mut state, Some(managed)),
            UiAction::Management(command) => execute_management(&mut state, Some(managed), command),
            UiAction::OpenSessions => refresh_sessions(&mut state, Some(managed)),
            UiAction::RenameConversation { path, title } => {
                rename_session(&mut state, Some(managed), &path, &title)
            }
            UiAction::DeleteConversation(path) => {
                preferences.session_list_view =
                    Some(SavedSessionList::Conversation(Box::new(state)));
                return Ok(TuiOutcome::DeleteConversation(path));
            }
        }
    }
}

fn open_configuration(state: &mut TuiState, managed: Option<&ManagedTuiContext>) {
    if let Some(controller) = managed.and_then(|context| context.model_management.as_ref()) {
        state.management = Some(model_management::ManagementState::configuration(
            controller.lock().unwrap().view(),
        ));
        state.models = None;
        state.sessions = None;
    }
}

fn open_management(state: &mut TuiState, managed: Option<&ManagedTuiContext>) {
    if let Some(controller) = managed.and_then(|context| context.model_management.as_ref()) {
        state.management = Some(model_management::ManagementState::selection(
            controller.lock().unwrap().view(),
        ));
        state.models = None;
        state.sessions = None;
    }
}

fn refresh_configuration(state: &mut TuiState, managed: Option<&ManagedTuiContext>, poll: bool) {
    let Some(controller) = managed.and_then(|context| context.model_management.as_ref()) else {
        return;
    };
    let mut controller = controller.lock().unwrap();
    if poll {
        controller.poll();
    }
    let view = controller.view();
    state.model_identity = view
        .current_identity
        .clone()
        .unwrap_or_else(|| "未选择模型".to_owned());
    state.model_presentation = view.current_presentation.clone();
    state.submission_blocked = controller.can_submit().err().or_else(|| {
        view.session_error
            .as_ref()
            .map(|error| format!("会话未就绪：{error}；/sessions 重新打开会话或 /new 新建"))
    });
    state.configuration_details = model_management::configuration_details(&view);
    if let Some(overlay) = state.management.as_mut() {
        overlay.refresh(view);
    }
}

fn execute_management(
    state: &mut TuiState,
    managed: Option<&ManagedTuiContext>,
    command: crate::model_management::Command,
) {
    let Some(controller) = managed.and_then(|context| context.model_management.as_ref()) else {
        return;
    };
    let Some(overlay) = state.management.as_mut() else {
        if matches!(command, crate::model_management::Command::CancelActivity) {
            let mut controller = controller.lock().unwrap();
            let version = controller.view().version;
            let _ = controller.execute_at(command, &version);
        }
        return;
    };
    let mut controller = controller.lock().unwrap();
    let result = controller.execute_at(command, &overlay.view.version);
    overlay.receive(controller.view(), result);
    let close = overlay.take_close();
    drop(controller);
    if close {
        state.management = None;
    }
    refresh_configuration(state, managed, false);
}

fn rename_session(
    state: &mut TuiState,
    managed: Option<&ManagedTuiContext>,
    path: &std::path::Path,
    title: &str,
) {
    let Some(managed) = managed else {
        return;
    };
    match managed.catalog.rename(path, title) {
        Ok(()) => {
            if let Some(popup) = &mut state.sessions {
                popup.rename = None;
            }
            if let Some(popup) = &mut state.sessions {
                popup.feedback = None;
            }
            refresh_sessions(state, Some(managed));
        }
        Err(error) => {
            if let Some(popup) = &mut state.sessions {
                popup.feedback = Some(format!("标题保存失败：{error:?}；Enter 重试，Esc 取消"));
                popup.feedback_scroll = 0;
            }
        }
    }
}

fn refresh_sessions(state: &mut TuiState, managed: Option<&ManagedTuiContext>) {
    let Some(managed) = managed else {
        state.open_sessions(Vec::new());
        state.sessions.as_mut().unwrap().list_error =
            Some("会话列表仅在托管 TUI 中可用；Esc 返回".to_owned());
        return;
    };
    match managed.catalog.list() {
        Ok(entries) => {
            let now = SystemTime::now();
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
                    let title = entry
                        .custom_title()
                        .map(str::to_owned)
                        .or_else(|| entry.user_messages().first().cloned())
                        .unwrap_or_else(|| {
                            if available {
                                "未命名对话".to_owned()
                            } else {
                                "不可恢复的对话".to_owned()
                            }
                        });
                    SessionListItem {
                        path: entry.path().to_path_buf(),
                        search_text: format!("{} {}", title, entry.user_messages().join(" "))
                            .to_lowercase(),
                        label: title,
                        detail: format!(
                            "{} · {}",
                            format_session_activity(entry.modified(), now),
                            label
                        ),
                        available,
                        current,
                    }
                })
                .collect();
            state.refresh_session_items(items);
        }
        Err(error) => {
            if state.sessions.is_none() {
                state.open_sessions(Vec::new());
            }
            state.sessions.as_mut().unwrap().list_error = Some(format!(
                "会话列表读取失败：{error:?}；Ctrl+L 重试，Esc 返回"
            ));
        }
    }
}

fn format_session_activity(modified: Option<SystemTime>, now: SystemTime) -> String {
    let Some(elapsed) = modified.and_then(|value| now.duration_since(value).ok()) else {
        return "activity unknown".to_owned();
    };
    match elapsed {
        value if value < Duration::from_secs(60) => "just now".to_owned(),
        value if value < Duration::from_secs(60 * 60) => {
            format!("{}m ago", value.as_secs() / 60)
        }
        value if value < Duration::from_secs(24 * 60 * 60) => {
            format!("{}h ago", value.as_secs() / (60 * 60))
        }
        value => format!("{}d ago", value.as_secs() / (24 * 60 * 60)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Input,
    Activity,
    Timeline,
    Detail,
    Metadata,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ObservationMode {
    #[default]
    Auto,
    Hidden,
    Open,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TuiRegions {
    conversation: Rect,
    timeline: Rect,
    detail: Rect,
}

#[derive(Debug, Clone, Copy)]
struct ScrollViewport {
    offset: usize,
    max_offset: usize,
    content_lines: usize,
    viewport_lines: usize,
    page_lines: usize,
    follow_tail: bool,
}

impl ScrollViewport {
    fn new_following_tail() -> Self {
        Self {
            offset: 0,
            max_offset: 0,
            content_lines: 0,
            viewport_lines: 0,
            page_lines: 1,
            follow_tail: true,
        }
    }

    fn set_dimensions(&mut self, content_lines: usize, viewport_lines: usize) {
        self.content_lines = content_lines;
        self.viewport_lines = viewport_lines;
        self.max_offset = content_lines.saturating_sub(viewport_lines);
        self.page_lines = viewport_lines.saturating_sub(2).max(1);
        self.offset = if self.follow_tail {
            self.max_offset
        } else {
            self.offset.min(self.max_offset)
        };
    }

    fn scroll_up(&mut self, lines: usize) {
        if self.max_offset == 0 {
            return;
        }
        self.offset = self.offset.saturating_sub(lines);
        self.follow_tail = false;
    }

    fn scroll_down(&mut self, lines: usize) {
        self.offset = self.offset.saturating_add(lines).min(self.max_offset);
        self.follow_tail = self.offset == self.max_offset;
    }

    fn page_up(&mut self) {
        self.scroll_up(self.page_lines);
    }

    fn page_down(&mut self) {
        self.scroll_down(self.page_lines);
    }

    fn jump_to_start(&mut self) {
        self.offset = 0;
        self.follow_tail = false;
    }

    fn jump_to_end(&mut self) {
        self.offset = self.max_offset;
        self.follow_tail = true;
    }

    #[cfg(test)]
    fn offset(self) -> usize {
        self.offset
    }

    fn scrollbar_metrics(self) -> Option<ScrollbarMetrics> {
        (self.viewport_lines > 0 && self.content_lines > self.viewport_lines).then_some(
            ScrollbarMetrics {
                content_lines: self.content_lines,
                viewport_lines: self.viewport_lines,
                position: self.offset,
            },
        )
    }

    #[cfg(test)]
    fn follows_tail(self) -> bool {
        self.follow_tail
    }
}

enum UiAction {
    Continue,
    Submit(String),
    OpenSessions,
    NewConversation,
    SwitchConversation(PathBuf),
    SwitchModel(String),
    OpenManagement,
    OpenConfiguration,
    Management(crate::model_management::Command),
    SelectModel(crate::model_management::ModelChoice),
    DeleteConversation(PathBuf),
    RenameConversation { path: PathBuf, title: String },
    Exit,
}

#[derive(Debug, Clone)]
pub struct SessionListItem {
    pub path: PathBuf,
    pub label: String,
    pub detail: String,
    pub search_text: String,
    pub available: bool,
    pub current: bool,
}

struct ModelPopup {
    selected: usize,
    detail_scroll: u16,
    detail_max_scroll: u16,
    error: Option<String>,
}

struct SessionRename {
    path: PathBuf,
    editor: InputEditor,
}

struct SessionPopup {
    items: Vec<SessionListItem>,
    selected: usize,
    delete_armed: bool,
    area: Rect,
    offset: usize,
    query: InputEditor,
    rename: Option<SessionRename>,
    filtered: Vec<usize>,
    feedback: Option<String>,
    list_error: Option<String>,
    feedback_scroll: u16,
    feedback_max_scroll: u16,
}

impl SessionPopup {
    fn selected_item(&self) -> Option<&SessionListItem> {
        self.filtered
            .get(self.selected)
            .and_then(|index| self.items.get(*index))
    }
    fn filter(&mut self, preferred: Option<&std::path::Path>, fallback: usize) {
        let query = self.query.text.to_lowercase();
        self.filtered = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.label.to_lowercase().contains(&query) || item.search_text.contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        self.selected = self
            .filtered
            .iter()
            .position(|index| Some(self.items[*index].path.as_path()) == preferred)
            .unwrap_or(fallback.min(self.filtered.len().saturating_sub(1)));
        self.offset = 0;
        self.area = Rect::default();
    }
}

#[derive(Default)]
struct ToolDetail {
    tool_name: String,
    arguments: Option<String>,
    output: Option<String>,
    is_error: bool,
}

struct TimelineItem {
    summary: Option<String>,
    label: String,
    call_id: Option<(String, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollDrag {
    Conversation {
        pointer_row: u16,
        offset: usize,
        thumb_start: u16,
        geometry: ScrollbarGeometry,
    },
}

impl ScrollDrag {
    fn begin(row: u16, offset: usize, geometry: ScrollbarGeometry) -> Self {
        Self::Conversation {
            pointer_row: row,
            offset,
            thumb_start: geometry.thumb_start,
            geometry,
        }
    }

    fn move_to(&mut self, row: u16, viewport: &mut ScrollViewport) {
        let Self::Conversation {
            pointer_row,
            offset,
            thumb_start,
            geometry,
        } = self;
        let travel = geometry.track.height - geometry.thumb_len;
        let delta = i128::from(row) - i128::from(*pointer_row);
        if travel == 0 || delta == 0 {
            return;
        }
        let target_thumb = i128::from(*thumb_start) + delta;
        let max = geometry.max_offset as i128;
        // Retain the unquantized content position at capture. A zero-distance
        // drag must not invert the rounded thumb position back into a new offset.
        let change = delta * max / i128::from(travel);
        viewport.offset = if target_thumb <= 0 {
            0
        } else if target_thumb >= i128::from(travel) {
            geometry.max_offset
        } else {
            (*offset as i128 + change).clamp(0, max) as usize
        };
        viewport.follow_tail = viewport.offset == geometry.max_offset;
        if viewport.offset == 0 || viewport.offset == geometry.max_offset {
            // Forget distance travelled beyond an endpoint so reversing the
            // pointer responds on its next row, even outside the original track.
            *pointer_row = row;
            *offset = viewport.offset;
            *thumb_start = if viewport.offset == 0 { 0 } else { travel };
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextGaugePhase {
    Normal,
    Approaching,
    AtThreshold,
    Compacting,
    CompactionFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContextGauge {
    tokens: u64,
    input_capacity_tokens: u64,
    threshold_tokens: u64,
    source: ContextTokenSource,
    phase: ContextGaugePhase,
}

#[derive(Default)]
struct ConversationLayoutCache {
    width: u16,
    lines: Vec<ConversationLine>,
    anchor: Option<ConversationPosition>,
    projected_offset: usize,
    messages: Vec<CachedMessageLayout>,
}

struct CachedMessageLayout {
    id: usize,
    revision: u64,
    lines: Vec<ConversationLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ConversationPosition {
    entry: usize,
    part: usize,
    field: u8,
    byte: usize,
}

#[derive(Clone)]
struct ConversationLine {
    text: String,
    position: ConversationPosition,
    presentation: MessagePresentation,
    spans: Vec<Span<'static>>,
}

#[derive(Clone, Copy, Default)]
enum MessagePresentation {
    #[default]
    Plain,
    User,
    Agent,
    Error,
    System,
    Checkpoint,
}

fn context_phase(tokens: u64, threshold_tokens: u64) -> ContextGaugePhase {
    if tokens >= threshold_tokens {
        ContextGaugePhase::AtThreshold
    } else if tokens >= threshold_tokens.saturating_mul(3) / 4 {
        ContextGaugePhase::Approaching
    } else {
        ContextGaugePhase::Normal
    }
}

#[derive(Default)]
struct InputEditor {
    text: String,
    cursor_byte: usize,
    preferred_column: Option<usize>,
    viewport_row: usize,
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

struct InputRow {
    start: usize,
    end: usize,
}

impl InputEditor {
    fn insert(&mut self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let clean = normalized.chars().fold(String::new(), |mut output, ch| {
            if ch == '\t' {
                output.push_str("    ");
            } else if ch == '\n' || !ch.is_control() {
                output.push(ch);
            }
            output
        });
        self.text.insert_str(self.cursor_byte, &clean);
        self.cursor_byte += clean.len();
        self.preferred_column = None;
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn previous(&self) -> usize {
        self.text[..self.cursor_byte]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next(&self) -> usize {
        self.cursor_byte
            + self.text[self.cursor_byte..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }

    fn rows(&self, width: usize) -> Vec<InputRow> {
        let width = width.max(1);
        let mut rows = Vec::new();
        let (mut start, mut columns) = (0, 0);
        for (byte, ch) in self.text.char_indices() {
            if ch == '\n' {
                rows.push(InputRow { start, end: byte });
                start = byte + 1;
                columns = 0;
                continue;
            }
            let size = UnicodeWidthChar::width(ch).unwrap_or(0);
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

    fn position(&self, rows: &[InputRow]) -> (usize, usize) {
        let row = rows
            .iter()
            .rposition(|row| row.start <= self.cursor_byte)
            .unwrap_or(0);
        (row, self.text[rows[row].start..self.cursor_byte].width())
    }

    fn edit_key(&mut self, key: KeyCode, width: usize) {
        if matches!(key, KeyCode::Up | KeyCode::Down) {
            let rows = self.rows(width);
            let (row, column) = self.position(&rows);
            let desired = *self.preferred_column.get_or_insert(column);
            let target = if key == KeyCode::Up {
                row.saturating_sub(1)
            } else {
                (row + 1).min(rows.len() - 1)
            };
            let line = &rows[target];
            let mut column = 0;
            self.cursor_byte = line.start;
            for (offset, ch) in self.text[line.start..line.end].char_indices() {
                let next_column = column + UnicodeWidthChar::width(ch).unwrap_or(0);
                let next = line.start + offset + ch.len_utf8();
                if next_column > desired
                    || (next == line.end
                        && rows.get(target + 1).is_some_and(|row| row.start == next))
                {
                    break;
                }
                self.cursor_byte = next;
                column = next_column;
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
    }
}

#[derive(Clone, Copy)]
enum ModelAccessNotice {
    SwitchWhileRunning,
    ConfigureWhileRunning,
}
impl ModelAccessNotice {
    fn label(self, width: u16) -> String {
        let (full, short) = match self {
            Self::SwitchWhileRunning => ("运行中无法切换模型；Esc 取消后再试", "运行中不可切换"),
            Self::ConfigureWhileRunning => {
                ("运行中无法配置接入；结束或取消后再试", "运行中不可配置")
            }
        };
        if full.width() <= usize::from(width) {
            full.to_owned()
        } else {
            truncate_columns(short, width)
        }
    }
}

enum ComposerFeedback {
    Submission(String),
    UnknownCommand(String),
    ExitWhileRunning,
}
impl ComposerFeedback {
    fn text(&self) -> String {
        match self {
            Self::Submission(error) => format!("问题尚未发送：{error}"),
            Self::UnknownCommand(command) => format!("未知命令：{command}；输入 / 查看命令"),
            Self::ExitWhileRunning => {
                "任务运行中；Esc 取消后可正常退出，Ctrl+C 立即退出".to_owned()
            }
        }
    }
}

struct TuiState {
    access_context: crate::access_diagnostics::AccessContext,
    activity: RunActivity,
    thread_id: String,
    session_id: String,
    repository_root: String,
    model_identity: String,
    model_presentation: Option<crate::app_config::ModelPresentation>,
    model_profiles: Vec<ModelListItem>,
    models: Option<ModelPopup>,
    management: Option<model_management::ManagementState>,
    management_available: bool,
    input: InputEditor,
    steering_enabled: bool,
    pending_inputs: pending_inputs::PendingInputs,
    scheduled_starts: std::collections::VecDeque<codebase_agent::TurnInput>,
    queue_ready: bool,
    recorded_inputs: std::collections::HashSet<String>,
    committed_answers: std::collections::HashSet<(u64, u64)>,
    active_turn_id: Option<codebase_agent::TurnId>,
    input_feedback: Option<ComposerFeedback>,
    submission_blocked: Option<String>,
    model_access_notice: Option<ModelAccessNotice>,
    conversation: Conversation,
    active_answer: Option<usize>,
    process_scope: Option<codebase_agent::ContentScope>,
    content_scope: Option<codebase_agent::ContentScope>,
    last_content_scope: Option<codebase_agent::ContentScope>,
    conversation_layout: ConversationLayoutCache,
    activity_clock: Instant,
    timeline: Vec<TimelineItem>,
    active_group: Option<usize>,
    selected_activity: Option<(usize, usize)>,
    selected_timeline: Option<usize>,
    focus: Focus,
    running: bool,
    detail_expanded: bool,
    conversation_scroll: ScrollViewport,
    detail_scroll: ScrollViewport,
    regions: TuiRegions,
    configuration_details: Option<String>,
    sessions: Option<SessionPopup>,
    has_conversation_history: bool,
    managed_commands: bool,
    slash_selection: usize,
    slash_completion_hidden: bool,
    context_gauge: Option<ContextGauge>,
    scroll_drag: Option<ScrollDrag>,
    observation_mode: ObservationMode,
    body_area: Rect,
    conversation_unread: usize,
    latest_region: Rect,
    input_region: Rect,
    timeline_latest_region: Rect,
    timeline_list: ListState,
    timeline_follow: bool,
    timeline_unread: usize,
    observation_area: Rect,
    observation_toggle: Rect,
    observation_auto: Rect,
    metadata_toggle: Rect,
    metadata_region: Rect,
    metadata_expanded: bool,
    metadata_scroll: ScrollViewport,
}

impl TuiState {
    fn activity_animation_visible(&self) -> bool {
        if !self.running
            || self.management.is_some()
            || self.models.is_some()
            || self.sessions.is_some()
            || self.regions.conversation.width <= 4
            || self.regions.conversation.height <= 2
        {
            return false;
        }
        let Some(id) = self.active_group else {
            return false;
        };
        let Some(group) = self.conversation.group(id) else {
            return false;
        };
        self.conversation_layout
            .lines
            .iter()
            .skip(self.conversation_scroll.offset)
            .take(usize::from(self.regions.conversation.height - 2))
            .any(|line| {
                self.conversation
                    .is_group_segment(line.position.entry, Some(id))
                    && group.has_breathing_line(
                        line.position,
                        &line.spans,
                        &self.activity,
                        self.active_answer.is_some(),
                    )
            })
    }

    fn with_preferences(metadata: TuiMetadata, preferences: &mut TuiPreferences) -> Self {
        let mut state = Self::new(metadata);
        if let Some(previous) = preferences.model_switch_view.take() {
            let fresh = state;
            state = *previous;
            state.thread_id = fresh.thread_id;
            state.session_id = fresh.session_id;
            state.repository_root = fresh.repository_root;
            state.model_identity = fresh.model_identity;
            state.access_context = fresh.access_context;
            state.model_presentation = fresh.model_presentation;
            state.model_profiles = fresh.model_profiles;
            state.context_gauge = fresh.context_gauge;
            state.configuration_details = fresh.configuration_details;
            state.running = false;
            state.activity = RunActivity::default();
            state.active_answer = None;
            state.process_scope = None;
            state.content_scope = None;
            state.last_content_scope = None;
            state.active_group = None;
            state.models = None;
            if let Some((choice, error)) = preferences.selection_failure.take() {
                if let Some(overlay) = &mut state.management {
                    overlay.selection_failed(choice, error);
                }
            } else {
                state.management = None;
                if preferences.model_selection_error.is_none() {
                    state.input_feedback = None;
                    state.submission_blocked = None;
                }
            }
            state.model_access_notice = None;
            state.sessions = None;
            state.scroll_drag = None;
        }
        if let Some(saved) = preferences.session_list_view.take() {
            match saved {
                SavedSessionList::Conversation(previous) => {
                    let fresh = state;
                    state = *previous;
                    if fresh.session_id == "not-started" {
                        let popup = state.sessions.take();
                        let draft = state.input;
                        state = fresh;
                        state.sessions = popup;
                        state.input = draft;
                    } else {
                        state.session_id = fresh.session_id;
                        state.context_gauge = fresh.context_gauge;
                    }
                }
                SavedSessionList::Blank(popup) => state.sessions = Some(popup),
            }
            if let Some(popup) = &mut state.sessions {
                popup.delete_armed = false;
            }
            state.scroll_drag = None;
        }
        if let Some(error) = preferences.submission_error.take() {
            state.input_feedback = Some(ComposerFeedback::Submission(error));
        }
        if let Some(error) = preferences.model_selection_error.take() {
            state.open_model_popup(Some(error));
        }
        if let Some(popup) = preferences.switched_session_popup.take() {
            state.sessions = Some(popup);
        }
        if let Some(message) = preferences.session_feedback.take() {
            if state.sessions.is_none() {
                state.open_sessions(Vec::new());
            }
            let popup = state.sessions.as_mut().unwrap();
            popup.feedback = Some(message);
            popup.feedback_scroll = 0;
        }
        state.observation_mode = preferences.observation_mode;
        state
    }

    fn handle_event_with_preferences(
        &mut self,
        event: Event,
        preferences: &mut TuiPreferences,
    ) -> UiAction {
        let action = self.handle_event(event);
        preferences.observation_mode = self.observation_mode;
        action
    }

    fn new(metadata: TuiMetadata) -> Self {
        let has_conversation_history = metadata
            .restored_session
            .as_ref()
            .is_some_and(|restored| restored.history_entries > 0)
            || metadata.thread_id == "unrecovered";
        let mut conversation = Conversation::default();
        let mut timeline = Vec::new();
        let mut restored_scope: Option<(String, u64)> = None;
        let mut restored_group: Option<usize> = None;
        let mut restored_answer: Option<usize> = None;

        if let Some(restored) = &metadata.restored_session {
            conversation.push(format!(
                "System\nRecovered {} model-visible history entries into a new Session. 历史工具和已确认过程回复见工作过程；不重放旧运行状态。",
                restored.history_entries
            ));
            timeline.push(TimelineItem {
                summary: None,
                label: "── 历史事实 · 非执行过程重放 ──".to_owned(),
                call_id: None,
            });
            for entry in &restored.conversation {
                match entry {
                    RestoredConversationEntry::TurnStarted {
                        session_id,
                        turn_id,
                    } => {
                        restored_scope = Some((session_id.clone(), *turn_id));
                        restored_group = None;
                        restored_answer = None;
                        continue;
                    }
                    RestoredConversationEntry::TurnCompleted { elapsed_ms } => {
                        if let (Some(id), Some(elapsed_ms)) = (restored_answer.take(), *elapsed_ms)
                        {
                            conversation.set_elapsed(id, elapsed_ms);
                        }
                        if let Some(id) = restored_group.take() {
                            conversation
                                .group_mut(id)
                                .unwrap()
                                .finish(GroupOutcome::Completed, false);
                        }
                        restored_scope = None;
                        continue;
                    }
                    RestoredConversationEntry::TurnFailed(_)
                    | RestoredConversationEntry::TurnCancelled
                    | RestoredConversationEntry::Interrupted => {
                        if let Some(id) = restored_group.take() {
                            conversation.group_mut(id).unwrap().finish(
                                match entry {
                                    RestoredConversationEntry::TurnCancelled => {
                                        GroupOutcome::Cancelled
                                    }
                                    RestoredConversationEntry::Interrupted => {
                                        GroupOutcome::Interrupted
                                    }
                                    _ => GroupOutcome::Failed,
                                },
                                false,
                            );
                        }
                        restored_scope = None;
                    }
                    _ => {}
                }
                match entry {
                    RestoredConversationEntry::AssistantProcessMessage {
                        session_id,
                        turn_id,
                        message_id,
                        content,
                    } => {
                        let id = *restored_group.get_or_insert_with(|| {
                            conversation.push_activity(ActivityGroup::new(
                                session_id.clone(),
                                Some(*turn_id),
                            ))
                        });
                        conversation.continue_activity(id, None);
                        conversation
                            .group_mut(id)
                            .unwrap()
                            .add_process_message(message_id.clone(), content.clone());
                        continue;
                    }
                    RestoredConversationEntry::ToolCall(tool) => {
                        let id = *restored_group.get_or_insert_with(|| {
                            conversation.push_activity(ActivityGroup::new(
                                tool.session_id.clone(),
                                Some(tool.turn_id),
                            ))
                        });
                        conversation.continue_activity(id, None);
                        let group = conversation.group_mut(id).unwrap();
                        let node = group.add_tool(tool.call_id);
                        node.status = if tool.outcome_unknown || tool.output.is_none() {
                            ToolStatus::Unknown
                        } else if tool.is_error {
                            ToolStatus::Failure
                        } else {
                            ToolStatus::Success
                        };
                        let key = (tool.session_id.clone(), tool.call_id);
                        let outcome = if tool.outcome_unknown {
                            "结果未知"
                        } else if tool.output.is_none() {
                            "未记录结果"
                        } else if tool.is_error {
                            "工具错误"
                        } else {
                            "结果已保存"
                        };
                        timeline.push(TimelineItem {
                            summary: Some(format!(
                                "历史 · {outcome} · #{} · {} · T{}",
                                tool.call_id, tool.tool_name, tool.turn_id
                            )),
                            label: format!(
                                "历史 #{} T{} · {} · {}",
                                tool.sequence, tool.turn_id, tool.tool_name, outcome
                            ),
                            call_id: Some(key.clone()),
                        });
                        conversation.tools.insert(
                            key,
                            ToolDetail {
                                tool_name: tool.tool_name.clone(),
                                arguments: Some(tool.arguments.clone()),
                                output: Some(tool.output.clone().unwrap_or_else(|| {
                                    "未记录结果；不代表工具仍在运行。".to_owned()
                                })),
                                is_error: tool.is_error,
                            },
                        );
                        continue;
                    }
                    RestoredConversationEntry::ToolCalls { .. }
                    | RestoredConversationEntry::ToolOutput { .. } => continue,
                    RestoredConversationEntry::SessionBoundary(session_id) => {
                        restored_scope = None;
                        restored_group = None;
                        timeline.push(TimelineItem {
                            summary: None,
                            label: format!("历史 Session {session_id}"),
                            call_id: None,
                        })
                    }
                    RestoredConversationEntry::CompactionBoundary { sequence } => {
                        if let Some(id) = restored_group {
                            conversation.continue_activity(id, None);
                            conversation.group_mut(id).unwrap().push_node(
                                ActivityNode::Checkpoint(format!(
                                    "── 历史已压缩{} ──",
                                    sequence.map_or_else(String::new, |s| format!(
                                        " · checkpoint #{s}"
                                    ))
                                )),
                            );
                            continue;
                        }
                        timeline.push(TimelineItem {
                            summary: None,
                            label: format!(
                                "历史 checkpoint {}",
                                sequence.map_or_else(
                                    || "未知序号".to_owned(),
                                    |value| format!("#{value}")
                                )
                            ),
                            call_id: None,
                        })
                    }
                    _ => {}
                }
                match entry {
                    RestoredConversationEntry::UserMessage(content) => {
                        conversation.push_message(
                            MessagePresentation::User,
                            "You (recovered)",
                            content,
                            DeliveryState::Delivered,
                        );
                        if let Some((session, turn)) = &restored_scope
                            && restored_group.is_none()
                        {
                            restored_group =
                                Some(conversation.push_activity(ActivityGroup::new(
                                    session.clone(),
                                    Some(*turn),
                                )));
                        }
                        continue;
                    }
                    RestoredConversationEntry::AssistantMessage { content, delivered } => {
                        let id = conversation.push_message(
                            MessagePresentation::Agent,
                            if *delivered {
                                "Agent (recovered)"
                            } else {
                                "Agent (not delivered; recovered for audit)"
                            },
                            content,
                            if *delivered {
                                DeliveryState::Delivered
                            } else {
                                DeliveryState::Audit
                            },
                        );
                        if *delivered && restored_scope.is_some() {
                            restored_answer = Some(id);
                        }
                        continue;
                    }
                    _ => {}
                }
                conversation.push(match entry {
                    RestoredConversationEntry::SessionBoundary(session_id) => format!("---------------- Session {session_id} ----------------"),
                    RestoredConversationEntry::CompactionBoundary { sequence } => format!("---------------- 历史已压缩{} ----------------", sequence.map_or_else(String::new, |value| format!(" · checkpoint #{value}"))),
                    RestoredConversationEntry::UserMessage(content) => format!("You (recovered)\n{content}"),
                    RestoredConversationEntry::AssistantMessage { content, delivered } => if *delivered { format!("Agent (recovered)\n{content}") } else { format!("Agent (not delivered; recovered for audit)\n{content}") },
                    RestoredConversationEntry::TurnStarted { .. } | RestoredConversationEntry::TurnCompleted { .. } | RestoredConversationEntry::ToolCalls { .. } | RestoredConversationEntry::ToolOutput { .. } | RestoredConversationEntry::ToolCall(_) | RestoredConversationEntry::AssistantProcessMessage { .. } => unreachable!("work process entries are projected into their group"),
                    RestoredConversationEntry::CallOutcomeUnknown => "System\nTool outcome unknown after interruption; the call was not retried automatically.".to_owned(),
                    RestoredConversationEntry::TurnFailed(kind) => format!("System\nTurn failed: {kind}."),
                    RestoredConversationEntry::TurnCancelled => "System\nTurn cancelled; persisted facts above were retained.".to_owned(),
                    RestoredConversationEntry::Interrupted => "System\nSession interrupted; persisted facts above were retained.".to_owned(),
                });
            }
            if let Some(id) = restored_group {
                conversation
                    .group_mut(id)
                    .unwrap()
                    .finish(GroupOutcome::Interrupted, false);
            }
            conversation.push(format!("System\nCurrent Session: {}", metadata.session_id));
        }
        let context_gauge = metadata.restored_session.as_ref().and_then(|restored| {
            restored.context.map(|context| ContextGauge {
                tokens: context.tokens,
                input_capacity_tokens: context.input_capacity_tokens,
                threshold_tokens: context.threshold_tokens,
                source: context.source,
                phase: context_phase(context.tokens, context.threshold_tokens),
            })
        });
        let mut state = Self {
            activity: RunActivity::default(),
            thread_id: metadata.thread_id,
            session_id: metadata.session_id,
            repository_root: metadata.repository_root,
            model_identity: metadata.model_identity,
            access_context: metadata.access_context,
            model_presentation: metadata.model_presentation,
            model_profiles: metadata.model_profiles,
            models: None,
            management: None,
            management_available: false,
            input: InputEditor::default(),
            // Blank/legacy views stay compatible; run_loop enables client delivery.
            steering_enabled: false,
            pending_inputs: pending_inputs::PendingInputs::default(),
            scheduled_starts: Default::default(),
            queue_ready: false,
            recorded_inputs: Default::default(),
            committed_answers: Default::default(),
            active_turn_id: None,
            input_feedback: None,
            submission_blocked: None,
            model_access_notice: None,
            conversation,
            active_answer: None,
            process_scope: None,
            content_scope: None,
            last_content_scope: None,
            conversation_layout: ConversationLayoutCache::default(),
            activity_clock: Instant::now(),
            timeline,
            active_group: None,
            selected_activity: None,
            selected_timeline: None,
            focus: Focus::Input,
            running: false,
            detail_expanded: false,
            conversation_scroll: ScrollViewport::new_following_tail(),
            detail_scroll: ScrollViewport::new_following_tail(),
            regions: TuiRegions::default(),
            configuration_details: None,
            sessions: None,
            has_conversation_history,
            managed_commands: false,
            slash_selection: 0,
            slash_completion_hidden: false,
            context_gauge,
            scroll_drag: None,
            observation_mode: ObservationMode::Auto,
            body_area: Rect::default(),
            conversation_unread: 0,
            latest_region: Rect::default(),
            input_region: Rect::default(),
            timeline_latest_region: Rect::default(),
            timeline_list: ListState::default(),
            timeline_follow: true,
            timeline_unread: 0,
            observation_area: Rect::default(),
            observation_toggle: Rect::default(),
            observation_auto: Rect::default(),
            metadata_toggle: Rect::default(),
            metadata_region: Rect::default(),
            metadata_expanded: false,
            metadata_scroll: ScrollViewport::new_following_tail(),
        };
        for event in metadata.recovery_events {
            state.timeline.push(TimelineItem {
                summary: Some(format!(
                    "恢复 · {}",
                    match &event {
                        ThreadRecoveryEvent::TailBytesDiscarded { bytes } =>
                            format!("清理不完整尾部 · {bytes} bytes"),
                        ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
                            interrupted_turn_id,
                            call_id,
                            ..
                        } => format!("结果未知 · 调用 #{call_id} · T{interrupted_turn_id}"),
                        ThreadRecoveryEvent::InterruptedRecorded {
                            interrupted_turn_id,
                            ..
                        } => format!("会话已中断 · T{interrupted_turn_id}"),
                    }
                )),
                label: format!("本次恢复 · {}", format_recovery_event(&event)),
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
        self.scroll_drag = None;
        if let Some(management) = self.management.as_mut() {
            return match management.handle_key(key) {
                model_management::Action::Continue => UiAction::Continue,
                model_management::Action::Close => {
                    self.management = None;
                    UiAction::Management(crate::model_management::Command::CancelActivity)
                }
                model_management::Action::Exit => UiAction::Exit,
                model_management::Action::Command(command) => UiAction::Management(command),
                model_management::Action::Select(choice) => UiAction::SelectModel(choice),
            };
        }
        if is_exit_key(key) {
            return UiAction::Exit;
        }
        if self
            .sessions
            .as_ref()
            .is_some_and(|popup| popup.delete_armed || popup.rename.is_some())
        {
            return self.handle_session_key(key);
        }
        if key.code == KeyCode::F(4) {
            return self.open_models();
        }
        if self.models.is_some() {
            return self.handle_model_key(key);
        }
        if self.sessions.is_some() {
            return self.handle_session_key(key);
        }
        if key.code == KeyCode::F(6) {
            if self.focus == Focus::Activity {
                self.focus = Focus::Input;
            } else {
                self.reveal_conversation();
                if let Some(target) = self.activity_targets().last().copied() {
                    self.select_activity(target);
                }
            }
            return UiAction::Continue;
        }
        if key.code == KeyCode::F(3) {
            if !self.observation_visible() {
                self.observation_mode = ObservationMode::Open;
                self.metadata_expanded = true;
            } else {
                self.metadata_expanded = !self.metadata_expanded;
            }
            self.metadata_scroll.jump_to_start();
            self.update_regions();
            if self.metadata_region.height > 0 {
                self.focus = Focus::Metadata;
            }
            return UiAction::Continue;
        }
        if key.code == KeyCode::F(2) {
            self.scroll_drag = None;
            self.observation_mode = if key.modifiers.contains(KeyModifiers::SHIFT) {
                ObservationMode::Auto
            } else if self.observation_visible() {
                ObservationMode::Hidden
            } else {
                ObservationMode::Open
            };
            self.update_regions();
            if self.observation_mode == ObservationMode::Open && self.observation_visible() {
                self.focus = if self.regions.timeline.height > 0 {
                    Focus::Timeline
                } else {
                    Focus::Detail
                };
            }
            return UiAction::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
            if self.running {
                self.input_feedback = Some(ComposerFeedback::ExitWhileRunning);
                return UiAction::Continue;
            }
            return UiAction::Exit;
        }
        if key.code == KeyCode::Tab {
            self.focus = match self.focus {
                Focus::Input if self.metadata_region.height > 0 => Focus::Metadata,
                Focus::Metadata if self.regions.timeline.height > 0 => Focus::Timeline,
                Focus::Metadata if self.regions.detail.height > 0 => Focus::Detail,
                Focus::Input if self.regions.timeline.height > 0 => Focus::Timeline,
                Focus::Input if self.regions.detail.height > 0 => Focus::Detail,
                Focus::Timeline if self.regions.detail.height > 0 => Focus::Detail,
                _ => Focus::Input,
            };
            return UiAction::Continue;
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Home => {
                    self.reveal_conversation();
                    self.conversation_layout.anchor = None;
                    self.conversation_scroll.jump_to_start();
                    return UiAction::Continue;
                }
                KeyCode::End => {
                    self.reveal_conversation();
                    self.return_to_latest();
                    return UiAction::Continue;
                }
                _ => {}
            }
        }
        if self.focus == Focus::Input {
            match key.code {
                KeyCode::PageUp => {
                    self.reveal_conversation();
                    self.conversation_layout.anchor = None;
                    self.conversation_scroll.page_up();
                    return UiAction::Continue;
                }
                KeyCode::PageDown => {
                    self.reveal_conversation();
                    self.conversation_layout.anchor = None;
                    self.conversation_scroll.page_down();
                    return UiAction::Continue;
                }
                _ => {}
            }
        }

        match self.focus {
            Focus::Input if !self.running || self.steering_enabled => match key.code {
                KeyCode::Char('u')
                    if self.steering_enabled
                        && !self.running
                        && key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    self.recover_rejected_draft();
                    UiAction::Continue
                }
                KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.input.insert("\n");
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    self.input.insert("\n");
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                KeyCode::Enter | KeyCode::F(7) if self.running && self.steering_enabled => {
                    if self.activity.cancellation_requested || self.input.text.trim().is_empty() {
                        return UiAction::Continue;
                    }
                    let content = self.input.text.clone();
                    self.input.clear();
                    if key.code == KeyCode::F(7) || self.pending_inputs.starting() {
                        self.pending_inputs
                            .enqueue(content)
                            .expect("nonempty composer");
                        UiAction::Continue
                    } else {
                        UiAction::Submit(content)
                    }
                }
                KeyCode::Enter | KeyCode::F(7) => {
                    let is_exact_command = self.managed_commands
                        && SLASH_COMMANDS
                            .iter()
                            .any(|command| command.accepts(&self.input.text));
                    if !self.slash_completion_hidden && !is_exact_command {
                        let suggestions = self.slash_suggestions();
                        if let Some(command) = suggestions.get(self.slash_selection)
                            && command.name != self.input.text
                        {
                            self.input = command.name.to_owned().into();
                            self.slash_completion_hidden = true;
                            return UiAction::Continue;
                        }
                    }
                    let multiline = self.input.text.contains('\n');
                    let question = if multiline {
                        self.input.text.clone()
                    } else {
                        self.input.text.trim().to_owned()
                    };
                    if question.trim().is_empty() {
                        UiAction::Continue
                    } else {
                        self.input.clear();
                        self.input_feedback = None;
                        self.slash_selection = 0;
                        self.slash_completion_hidden = false;
                        if multiline {
                            return UiAction::Submit(question);
                        }
                        let command_name = SLASH_COMMANDS
                            .iter()
                            .find(|command| command.accepts(&question))
                            .map_or(question.as_str(), |command| command.name);
                        match command_name {
                            "/models" => self.open_models(),
                            "/configure" if self.managed_commands => {
                                if self.running {
                                    self.model_access_notice =
                                        Some(ModelAccessNotice::ConfigureWhileRunning);
                                    UiAction::Continue
                                } else {
                                    UiAction::OpenConfiguration
                                }
                            }
                            "/sessions" => {
                                if self.managed_commands {
                                    UiAction::OpenSessions
                                } else {
                                    UiAction::Submit(question)
                                }
                            }
                            "/new" if self.managed_commands => {
                                if self.has_conversation_history {
                                    UiAction::NewConversation
                                } else {
                                    UiAction::Continue
                                }
                            }
                            command if self.managed_commands && command.starts_with('/') => {
                                self.input = question.clone().into();
                                self.slash_completion_hidden = true;
                                self.input_feedback =
                                    Some(ComposerFeedback::UnknownCommand(command.to_owned()));
                                UiAction::Continue
                            }
                            _ => UiAction::Submit(question),
                        }
                    }
                }
                KeyCode::Backspace => {
                    self.input.edit_key(
                        KeyCode::Backspace,
                        self.input_region.width.saturating_sub(6) as usize,
                    );
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                KeyCode::Esc if self.running => UiAction::Continue,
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
                    self.input.insert(&character.to_string());
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                KeyCode::Left
                | KeyCode::Right
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::Delete => {
                    self.input
                        .edit_key(key.code, self.input_region.width.saturating_sub(6) as usize);
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                _ => UiAction::Continue,
            },
            Focus::Timeline => {
                match key.code {
                    KeyCode::Up => self.select_previous_timeline(),
                    KeyCode::Down => self.select_next_timeline(),
                    KeyCode::Enter => {
                        self.detail_expanded = !self.detail_expanded;
                        self.detail_scroll.jump_to_start();
                        self.update_regions();
                        if self.detail_expanded {
                            self.timeline_follow = false;
                            self.focus = Focus::Detail;
                        }
                    }
                    KeyCode::PageUp => {
                        for _ in 0..timeline_content_height(self.regions.timeline).max(1) {
                            self.select_previous_timeline();
                        }
                    }
                    KeyCode::PageDown => {
                        for _ in 0..timeline_content_height(self.regions.timeline).max(1) {
                            self.select_next_timeline();
                        }
                    }
                    KeyCode::End => self.timeline_to_latest(),
                    _ => {}
                }
                UiAction::Continue
            }
            Focus::Detail => {
                match key.code {
                    KeyCode::Up => self.detail_scroll.scroll_up(1),
                    KeyCode::Down => self.detail_scroll.scroll_down(1),
                    KeyCode::PageUp => self.detail_scroll.page_up(),
                    KeyCode::PageDown => self.detail_scroll.page_down(),
                    KeyCode::Enter => {
                        self.detail_expanded = false;
                        self.update_regions();
                    }
                    KeyCode::End => self.timeline_to_latest(),
                    _ => {}
                }
                UiAction::Continue
            }
            Focus::Metadata => {
                match key.code {
                    KeyCode::Up => self.metadata_scroll.scroll_up(1),
                    KeyCode::Down => self.metadata_scroll.scroll_down(1),
                    KeyCode::PageUp => self.metadata_scroll.page_up(),
                    KeyCode::PageDown => self.metadata_scroll.page_down(),
                    KeyCode::Enter => {
                        self.metadata_expanded = false;
                        self.update_regions();
                    }
                    _ => {}
                }
                UiAction::Continue
            }
            Focus::Activity => {
                self.handle_activity_key(key.code);
                UiAction::Continue
            }
            Focus::Input => UiAction::Continue,
        }
    }

    fn handle_event(&mut self, event: Event) -> UiAction {
        match event {
            Event::Paste(text) if self.sessions.is_some() => {
                let popup = self.sessions.as_mut().unwrap();
                if let Some(rename) = &mut popup.rename {
                    rename
                        .editor
                        .insert(&text.split_whitespace().collect::<Vec<_>>().join(" "));
                } else if !popup.delete_armed {
                    popup
                        .query
                        .insert(&text.split_whitespace().collect::<Vec<_>>().join(" "));
                    popup.filter(None, 0);
                    popup.feedback = None;
                }
                UiAction::Continue
            }
            Event::Paste(text) if self.management.is_some() => {
                self.management.as_mut().unwrap().paste(&text);
                UiAction::Continue
            }
            Event::Paste(text)
                if (!self.running || self.steering_enabled)
                    && self.sessions.is_none()
                    && self.models.is_none()
                    && self.focus == Focus::Input =>
            {
                self.input.insert(&text);
                self.reset_slash_completion();
                UiAction::Continue
            }
            Event::Key(key) => self.handle_key(key),
            Event::Mouse(mouse) if self.management.is_some() => {
                self.scroll_drag = None;
                match self.management.as_mut().unwrap().handle_mouse(mouse) {
                    model_management::Action::Select(choice) => UiAction::SelectModel(choice),
                    model_management::Action::Command(command) => UiAction::Management(command),
                    _ => UiAction::Continue,
                }
            }
            Event::Mouse(mouse) => {
                self.handle_mouse(mouse);
                UiAction::Continue
            }
            Event::Resize(_, _) | Event::FocusLost => {
                self.scroll_drag = None;
                UiAction::Continue
            }
            _ => UiAction::Continue,
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        if self.management.is_some() {
            return;
        }
        if self.models.is_some() {
            match mouse.kind {
                MouseEventKind::ScrollUp => {
                    self.handle_model_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
                }
                MouseEventKind::ScrollDown => {
                    self.handle_model_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
                }
                _ => {}
            }
            return;
        }
        if self.sessions.is_some() {
            self.scroll_drag = None;
            if self
                .sessions
                .as_ref()
                .is_some_and(|popup| popup.delete_armed || popup.rename.is_some())
            {
                return;
            }
            match mouse.kind {
                MouseEventKind::ScrollUp => self.move_session_selection(-1),
                MouseEventKind::ScrollDown => self.move_session_selection(1),
                MouseEventKind::Down(MouseButton::Left) => {
                    let popup = self.sessions.as_mut().unwrap();
                    if popup.area.contains((mouse.column, mouse.row).into()) {
                        let index = popup.offset + usize::from(mouse.row - popup.area.y) / 2;
                        if index < popup.filtered.len() {
                            popup.selected = index;
                            popup.feedback = None;
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if !self.slash_suggestions().is_empty() {
            self.scroll_drag = None;
            return;
        }
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
            self.scroll_drag = None;
            if contains(self.observation_toggle, mouse.column, mouse.row) {
                self.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
                return;
            }
            if contains(self.observation_auto, mouse.column, mouse.row) {
                self.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT));
                return;
            }
            if contains(self.metadata_toggle, mouse.column, mouse.row) {
                self.handle_key(KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE));
                return;
            }
            if contains(self.metadata_region, mouse.column, mouse.row) {
                self.focus = Focus::Metadata;
                return;
            }
            if contains(self.input_region, mouse.column, mouse.row) {
                self.focus = Focus::Input;
                return;
            }
            if contains(self.timeline_latest_region, mouse.column, mouse.row) {
                self.timeline_to_latest();
                self.focus = if self.regions.timeline.height > 0 {
                    Focus::Timeline
                } else {
                    Focus::Detail
                };
                return;
            }
            let timeline = self.regions.timeline;
            if timeline.width > 2
                && timeline_content_height(timeline) > 0
                && contains(
                    Rect::new(
                        timeline.x + 1,
                        timeline.y + 1,
                        timeline.width - 2,
                        timeline_content_height(timeline),
                    ),
                    mouse.column,
                    mouse.row,
                )
            {
                let index = self.timeline_list.offset() + usize::from(mouse.row - timeline.y - 1);
                if index < self.timeline.len() {
                    self.select_timeline(index);
                }
                self.focus = Focus::Timeline;
                return;
            }
            if contains(self.regions.detail, mouse.column, mouse.row) {
                self.timeline_follow = false;
                self.focus = Focus::Detail;
                return;
            }
        }
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
            && contains(self.latest_region, mouse.column, mouse.row)
        {
            self.scroll_drag = None;
            self.return_to_latest();
            return;
        }
        if matches!(mouse.kind, MouseEventKind::Up(MouseButton::Left)) {
            self.scroll_drag = None;
            return;
        }
        let geometry = ScrollbarGeometry::new(self.regions.conversation, self.conversation_scroll);
        if matches!(mouse.kind, MouseEventKind::Drag(MouseButton::Left)) {
            if let Some(drag) = self.scroll_drag.as_mut() {
                let ScrollDrag::Conversation {
                    geometry: captured, ..
                } = drag;
                if geometry.is_some_and(|current| current.same_track(*captured)) {
                    drag.move_to(mouse.row, &mut self.conversation_scroll);
                } else {
                    self.scroll_drag = None;
                }
            }
            return;
        }
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
            && let Some(geometry) = geometry
            && contains(geometry.track, mouse.column, mouse.row)
        {
            self.scroll_drag = None;
            let row = mouse.row - geometry.track.y;
            if row < geometry.thumb_start {
                self.conversation_layout.anchor = None;
                self.conversation_scroll.page_up();
            } else if row >= geometry.thumb_start + geometry.thumb_len {
                self.conversation_layout.anchor = None;
                self.conversation_scroll.page_down();
            } else {
                self.scroll_drag = Some(ScrollDrag::begin(
                    mouse.row,
                    self.conversation_scroll.offset,
                    geometry,
                ));
            }
            return;
        }
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
            && contains(
                Rect::new(
                    self.regions.conversation.x + 2,
                    self.regions.conversation.y + 1,
                    self.regions.conversation.width.saturating_sub(4),
                    self.regions.conversation.height.saturating_sub(2),
                ),
                mouse.column,
                mouse.row,
            )
        {
            let y = mouse.row.saturating_sub(self.regions.conversation.y + 1) as usize;
            let position = self
                .conversation_layout
                .lines
                .get(self.conversation_scroll.offset + y)
                .map(|line| line.position);
            if let Some(position) = position
                && position.field == 0
                && self.conversation.group(position.entry).is_some()
            {
                let target = (position.entry, position.part);
                if self.activity_targets().contains(&target) {
                    self.select_activity(target);
                    self.toggle_activity(None);
                }
            }
            return;
        }
        let direction = match mouse.kind {
            MouseEventKind::ScrollUp => -1,
            MouseEventKind::ScrollDown => 1,
            _ => return,
        };
        self.scroll_drag = None;
        if contains(self.metadata_region, mouse.column, mouse.row) {
            if direction < 0 {
                self.metadata_scroll.scroll_up(3);
            } else {
                self.metadata_scroll.scroll_down(3);
            }
        } else if contains(self.regions.conversation, mouse.column, mouse.row) {
            self.conversation_layout.anchor = None;
            if direction < 0 {
                self.conversation_scroll.scroll_up(3);
            } else {
                self.conversation_scroll.scroll_down(3);
            }
        } else if contains(self.regions.timeline, mouse.column, mouse.row) {
            if direction < 0 {
                self.select_previous_timeline();
            } else {
                self.select_next_timeline();
            }
        } else if contains(self.regions.detail, mouse.column, mouse.row) {
            if direction < 0 {
                self.detail_scroll.scroll_up(3);
            } else {
                self.detail_scroll.scroll_down(3);
            }
        }
    }

    fn move_session_selection(&mut self, direction: i8) {
        let Some(popup) = self.sessions.as_mut() else {
            return;
        };
        if direction < 0 {
            popup.selected = popup.selected.saturating_sub(1);
        } else if !popup.filtered.is_empty() {
            popup.selected = (popup.selected + 1).min(popup.filtered.len() - 1);
        }
        popup.delete_armed = false;
        popup.feedback = None;
        popup.feedback_scroll = 0;
    }

    fn slash_suggestions(&self) -> Vec<&'static SlashCommand> {
        if !self.managed_commands
            || self.running
            || self.focus != Focus::Input
            || self.slash_completion_hidden
            || !self.input.text.starts_with('/')
            || self.input.text.contains(char::is_whitespace)
        {
            return Vec::new();
        }
        let mut suggestions = SLASH_COMMANDS
            .iter()
            .filter(|command| command.matches_prefix(&self.input.text))
            .collect::<Vec<_>>();
        suggestions.sort_by_key(|command| !command.accepts(&self.input.text));
        suggestions
    }

    fn reset_slash_completion(&mut self) {
        self.input_feedback = None;
        self.slash_selection = 0;
        self.slash_completion_hidden = false;
    }

    fn open_model_popup(&mut self, error: Option<String>) {
        self.sessions = None;
        self.models = Some(ModelPopup {
            selected: self
                .model_profiles
                .iter()
                .position(|item| item.current)
                .unwrap_or(0),
            detail_scroll: 0,
            detail_max_scroll: 0,
            error,
        });
    }

    fn open_models(&mut self) -> UiAction {
        if self.running {
            self.model_access_notice = Some(ModelAccessNotice::SwitchWhileRunning);
        } else if !self.managed_commands {
            self.open_model_popup(Some(
                "模型选择仅支持托管 TUI；使用 --profile 启动指定模型".to_owned(),
            ));
        } else if self.management_available {
            return UiAction::OpenManagement;
        } else {
            self.open_model_popup(None);
        }
        UiAction::Continue
    }

    fn handle_model_key(&mut self, key: KeyEvent) -> UiAction {
        if self.running {
            self.models = None;
            self.model_access_notice = Some(ModelAccessNotice::SwitchWhileRunning);
            return UiAction::Continue;
        }
        let popup = self.models.as_mut().unwrap();
        match key.code {
            KeyCode::Esc => self.models = None,
            KeyCode::Up if self.managed_commands => {
                popup.error = None;
                popup.selected = popup.selected.saturating_sub(1);
                popup.detail_scroll = 0;
            }
            KeyCode::Down if self.managed_commands => {
                popup.error = None;
                popup.selected =
                    (popup.selected + 1).min(self.model_profiles.len().saturating_sub(1));
                popup.detail_scroll = 0;
            }
            KeyCode::PageUp => popup.detail_scroll = popup.detail_scroll.saturating_sub(1),
            KeyCode::PageDown => {
                popup.detail_scroll = popup
                    .detail_scroll
                    .saturating_add(1)
                    .min(popup.detail_max_scroll)
            }
            KeyCode::Enter if self.managed_commands => {
                if let Some(item) = self.model_profiles.get(popup.selected) {
                    if item.current {
                        self.models = None;
                    } else if let Some(reason) = &item.unavailable_reason {
                        popup.error = Some(format!("模型不可用：{reason}"));
                    } else {
                        return UiAction::SwitchModel(item.profile_name.clone());
                    }
                }
            }
            _ => {}
        }
        UiAction::Continue
    }

    fn open_sessions(&mut self, items: Vec<SessionListItem>) {
        self.scroll_drag = None;
        self.sessions = Some(SessionPopup {
            selected: items.iter().position(|item| item.current).unwrap_or(0),
            filtered: (0..items.len()).collect(),
            feedback: None,
            list_error: None,
            feedback_scroll: 0,
            feedback_max_scroll: 0,
            items,
            query: InputEditor::default(),
            rename: None,
            delete_armed: false,
            area: Rect::default(),
            offset: 0,
        });
    }

    fn refresh_session_items(&mut self, items: Vec<SessionListItem>) {
        if let Some(popup) = &mut self.sessions {
            let path = popup.selected_item().map(|item| item.path.clone());
            let selected = popup.selected;
            popup.items = items;
            popup.list_error = None;
            popup.delete_armed = false;
            popup.filter(path.as_deref(), selected);
        } else {
            self.open_sessions(items);
        }
    }

    fn handle_session_key(&mut self, key: KeyEvent) -> UiAction {
        let popup = self.sessions.as_mut().expect("session popup is open");
        if key.code == KeyCode::PageUp {
            popup.feedback_scroll = popup.feedback_scroll.saturating_sub(1);
            return UiAction::Continue;
        }
        if key.code == KeyCode::PageDown {
            popup.feedback_scroll = popup
                .feedback_scroll
                .saturating_add(1)
                .min(popup.feedback_max_scroll);
            return UiAction::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.code == KeyCode::Char('l')
            && popup.rename.is_none()
            && !popup.delete_armed
        {
            return UiAction::OpenSessions;
        }
        if let Some(rename) = &mut popup.rename {
            match key.code {
                KeyCode::Esc => {
                    popup.rename = None;
                    popup.feedback = None;
                }
                KeyCode::Enter => {
                    return UiAction::RenameConversation {
                        path: rename.path.clone(),
                        title: rename.editor.text.clone(),
                    };
                }
                KeyCode::Char(ch)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    rename.editor.insert(&ch.to_string())
                }
                KeyCode::Backspace
                | KeyCode::Delete
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Home
                | KeyCode::End => {
                    rename.editor.edit_key(key.code, usize::MAX);
                }
                _ => {}
            }
            return UiAction::Continue;
        }
        if !popup.delete_armed
            && matches!(key.code, KeyCode::Char('r' | 'R'))
            && key.modifiers.contains(KeyModifiers::CONTROL)
        {
            if let Some(item) = popup.selected_item() {
                popup.rename = Some(SessionRename {
                    path: item.path.clone(),
                    editor: item.label.clone().into(),
                });
                popup.feedback = None;
            }
            return UiAction::Continue;
        }
        let delete = matches!(key.code, KeyCode::Char('d' | 'D'))
            && key.modifiers.contains(KeyModifiers::CONTROL);
        if popup.delete_armed && !delete && key.code != KeyCode::Esc {
            return UiAction::Continue;
        }
        if delete {
            let Some(item) = popup.selected_item() else {
                return UiAction::Continue;
            };
            if item.current && self.running {
                popup.feedback = Some("此会话仍在运行，结束后才能删除".to_owned());
                popup.delete_armed = false;
            } else if popup.delete_armed {
                let path = item.path.clone();
                popup.delete_armed = false;
                return UiAction::DeleteConversation(path);
            } else {
                popup.feedback = None;
                popup.delete_armed = true;
            }
            return UiAction::Continue;
        }
        match key.code {
            KeyCode::Esc if popup.delete_armed => {
                popup.delete_armed = false;
                popup.feedback = None;
            }
            KeyCode::Esc if !popup.query.text.is_empty() => {
                popup.query.clear();
                popup.filter(None, 0);
                popup.feedback = None;
            }
            KeyCode::Esc => {
                self.sessions = None;
            }
            KeyCode::Up => self.move_session_selection(-1),
            KeyCode::Down => self.move_session_selection(1),
            KeyCode::Enter => {
                let Some(item) = popup.selected_item() else {
                    return UiAction::Continue;
                };
                if item.current {
                    self.sessions = None;
                } else if !item.available {
                    popup.feedback = Some("此会话无法恢复，仍可删除".to_owned());
                } else {
                    return UiAction::SwitchConversation(item.path.clone());
                }
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                popup.query.insert(&ch.to_string());
                popup.filter(None, 0);
                popup.feedback = None;
            }
            KeyCode::Backspace
            | KeyCode::Delete
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Home
            | KeyCode::End => {
                let before = popup.query.text.clone();
                popup.query.edit_key(key.code, usize::MAX);
                if popup.query.text != before {
                    popup.filter(None, 0);
                }
                popup.feedback = None;
            }
            _ => {}
        }
        UiAction::Continue
    }

    fn activity_targets(&self) -> Vec<(usize, usize)> {
        let mut targets = Vec::new();
        for message in &self.conversation.messages {
            if let Some(group) = self.conversation.group(message.id)
                && group.nodes.iter().any(|node| node.segment == message.id)
            {
                targets.push((message.id, 0));
                if group.expanded {
                    for node in group.nodes.iter().filter(|node| node.segment == message.id) {
                        if matches!(&node.content, ActivityNode::Tool(_)) {
                            targets.push((message.id, node.id + 1));
                        }
                    }
                }
            }
        }
        targets
    }
    fn select_activity(&mut self, target: (usize, usize)) {
        self.selected_activity = Some(target);
        self.focus = Focus::Activity;
        if let Some(group) = self.conversation.group_mut(target.0) {
            group.manual = true;
        }
        update_conversation_viewport(self);
        if let Some(row) = self
            .conversation_layout
            .lines
            .iter()
            .position(|l| l.position.entry == target.0 && l.position.part == target.1)
        {
            let end = self.conversation_scroll.offset + self.conversation_scroll.viewport_lines;
            if row < self.conversation_scroll.offset {
                self.conversation_scroll.offset = row;
            } else if row >= end {
                self.conversation_scroll.offset =
                    row.saturating_sub(self.conversation_scroll.viewport_lines.saturating_sub(1));
            }
            self.conversation_scroll.follow_tail = false;
            self.conversation_layout.anchor = None;
        }
    }
    fn toggle_activity(&mut self, expanded: Option<bool>) {
        if let Some((id, part)) = self.selected_activity
            && let Some(group) = self.conversation.group_mut(id)
        {
            group.manual = true;
            if part == 0 {
                group.set_expanded(expanded.unwrap_or(!group.expanded));
            } else if let Some(ActivityNode::Tool(tool)) = group.node_mut(part - 1) {
                tool.expanded = expanded.unwrap_or(!tool.expanded);
            }
        }
    }
    fn handle_activity_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Up | KeyCode::Down => {
                let targets = self.activity_targets();
                if targets.is_empty() {
                    self.focus = Focus::Input;
                    return;
                }
                let index = self
                    .selected_activity
                    .and_then(|target| targets.iter().position(|t| *t == target))
                    .unwrap_or(0);
                let index = if key == KeyCode::Up {
                    index.saturating_sub(1)
                } else {
                    (index + 1).min(targets.len() - 1)
                };
                self.select_activity(targets[index]);
            }
            KeyCode::Left => self.toggle_activity(Some(false)),
            KeyCode::Right => self.toggle_activity(Some(true)),
            KeyCode::Enter => self.toggle_activity(None),
            KeyCode::PageUp => {
                self.conversation_layout.anchor = None;
                self.conversation_scroll.page_up();
            }
            KeyCode::PageDown => {
                self.conversation_layout.anchor = None;
                self.conversation_scroll.page_down();
            }
            _ => {}
        }
    }

    fn begin_turn(&mut self, question: String) {
        self.input_feedback = None;
        self.model_access_notice = None;
        self.has_conversation_history = true;
        self.active_answer = None;
        self.content_scope = None;
        self.last_content_scope = None;
        self.process_scope = None;
        self.activity = RunActivity {
            phase: RunPhase::Processing("运行中"),
            ..RunActivity::default()
        };
        self.active_turn_id = None;
        self.queue_ready = false;
        self.active_group = None;
        if !self.steering_enabled {
            self.conversation.push_message(
                MessagePresentation::User,
                "You",
                &question,
                DeliveryState::Delivered,
            );
            self.active_group = Some(
                self.conversation
                    .push_activity(ActivityGroup::new(self.session_id.clone(), None)),
            );
        }
        self.running = true;
    }

    fn finish_turn(&mut self, result: Result<codebase_agent::FinalAnswer, TurnError>) {
        self.finish_process_preview(false);
        self.model_access_notice = None;
        if matches!(
            self.input_feedback,
            Some(ComposerFeedback::ExitWhileRunning)
        ) {
            self.input_feedback = None;
        }
        if let Some(id) = self.active_group {
            let reading = !self.conversation_scroll.follow_tail || self.focus == Focus::Activity;
            let outcome = match &result {
                Ok(_) => GroupOutcome::Completed,
                Err(TurnError::Cancelled) => GroupOutcome::Cancelled,
                Err(_) => GroupOutcome::Failed,
            };
            self.conversation
                .group_mut(id)
                .unwrap()
                .finish(outcome, reading);
        }
        self.queue_ready = result.is_ok() && !self.activity.cancellation_requested;
        if self.steering_enabled {
            self.finish_input_delivery(&result);
        }
        self.content_scope = None;
        let active_answer = self.active_answer.take();
        if result.is_err()
            && let Some(id) = active_answer
        {
            let body = self
                .conversation
                .messages
                .iter()
                .find(|message| message.id == id)
                .map(|message| message.source[message.body_start..].to_owned());
            if let Some(body) = body {
                self.conversation
                    .replace_body(id, &body, DeliveryState::Audit);
            }
        }
        match result {
            Ok(answer) => {
                self.activity.finish(RunPhase::Completed);
                let already_committed = self.active_turn_id.is_some_and(|turn| {
                    self.committed_answers
                        .iter()
                        .any(|(id, _)| *id == turn.value())
                });
                if !already_committed
                    && !active_answer.is_some_and(|id| {
                        self.conversation.replace_body(
                            id,
                            answer.content(),
                            DeliveryState::Delivered,
                        )
                    })
                {
                    self.conversation.push_message(
                        MessagePresentation::Agent,
                        "Agent",
                        answer.content(),
                        DeliveryState::Delivered,
                    );
                }
                if let Some(id) = self
                    .conversation
                    .messages
                    .iter()
                    .rev()
                    .find(|message| {
                        matches!(message.presentation, MessagePresentation::Agent)
                            && message.delivery == DeliveryState::Delivered
                    })
                    .map(|message| message.id)
                {
                    self.conversation.set_elapsed(id, answer.elapsed_ms());
                }
            }
            Err(TurnError::Cancelled) => {
                self.activity.finish(RunPhase::Cancelled);
                self.conversation.push("System\nturn cancelled".to_owned());
            }
            Err(error) => {
                self.activity.finish(RunPhase::Failed);
                self.conversation.push(format!(
                    "Error\n{}",
                    user_error_with_context(&error, self.access_context)
                ));
            }
        }
        self.running = false;
        if let Some(gauge) = self.context_gauge.as_mut()
            && gauge.phase == ContextGaugePhase::Compacting
        {
            gauge.phase = context_phase(gauge.tokens, gauge.threshold_tokens);
        }
    }

    /// Display-only entry point for a later scoped content observer; no provider is wired here.
    #[allow(dead_code)]
    fn show_answer_preview(&mut self, source_snapshot: &str) {
        if !self.running {
            return;
        }
        if let Some(id) = self.active_answer {
            self.conversation
                .replace_body(id, source_snapshot, DeliveryState::Preview);
        } else {
            self.active_answer = Some(self.conversation.push_message(
                MessagePresentation::Agent,
                "Agent",
                source_snapshot,
                DeliveryState::Preview,
            ));
        }
    }

    fn observation_visible(&self) -> bool {
        self.body_area.width > 0
            && self.body_area.height > 0
            && match self.observation_mode {
                ObservationMode::Auto => self.body_area.width >= 132,
                ObservationMode::Hidden => false,
                ObservationMode::Open => true,
            }
    }

    fn observe_cancellation(&mut self, cancellation: &TurnCancellation) {
        if self.running && !self.activity.terminal() && cancellation.is_cancelled() {
            self.activity.cancellation_requested = true;
            if let Some(id) = self.active_group {
                self.conversation.group_mut(id);
            }
        }
    }

    fn reveal_conversation(&mut self) {
        if self.observation_visible() && self.body_area.width < 132 {
            self.observation_mode = ObservationMode::Hidden;
            self.update_regions();
            update_conversation_viewport(self);
        }
    }

    fn return_to_latest(&mut self) {
        self.conversation_scroll.jump_to_end();
        self.conversation_unread = 0;
        self.conversation_layout.anchor = None;
        self.latest_region = Rect::default();
    }

    fn update_regions(&mut self) {
        let mut regions = TuiRegions::default();
        self.metadata_region = Rect::default();
        self.metadata_toggle = Rect::default();
        let mut observation = Rect::default();
        if !self.observation_visible() {
            regions.conversation = self.body_area;
            self.focus = Focus::Input;
        } else if self.body_area.width >= 132 {
            regions.conversation = Rect {
                width: self.body_area.width - 40,
                ..self.body_area
            };
            observation = Rect {
                x: self.body_area.right() - 40,
                width: 40,
                ..self.body_area
            };
        } else {
            observation = self.body_area;
        }
        self.observation_area = observation;
        if observation.height >= 5 {
            self.metadata_toggle = Rect::new(
                observation.x + 2,
                observation.y + 1,
                observation.width.saturating_sub(4),
                1,
            );
            let meta_height = if self.metadata_expanded {
                (observation.height.saturating_sub(6)).min(10)
            } else {
                0
            };
            if meta_height > 0 {
                self.metadata_region = Rect::new(
                    observation.x + 1,
                    observation.y + 2,
                    observation.width.saturating_sub(2),
                    meta_height,
                );
            }
            let header_height = 3 + meta_height;
            observation = Rect::new(
                observation.x,
                observation.y + header_height,
                observation.width,
                observation.height.saturating_sub(header_height),
            );
        }
        if observation.height > 0 {
            if !self.detail_expanded {
                regions.timeline = observation;
            } else if observation.height < 12 {
                regions.detail = observation;
            } else {
                let split =
                    Layout::vertical([Constraint::Percentage(62), Constraint::Percentage(38)])
                        .split(observation);
                regions.timeline = split[0];
                regions.detail = split[1];
            }
        }
        if self.regions != regions {
            self.scroll_drag = None;
            self.latest_region = Rect::default();
            self.timeline_latest_region = Rect::default();
        }
        self.regions = regions;
        match self.focus {
            Focus::Metadata if self.metadata_region.height == 0 => {
                self.focus = if regions.timeline.height > 0 {
                    Focus::Timeline
                } else if regions.detail.height > 0 {
                    Focus::Detail
                } else {
                    Focus::Input
                };
            }
            Focus::Timeline if regions.timeline.height == 0 => {
                self.focus = if regions.detail.height > 0 {
                    Focus::Detail
                } else {
                    Focus::Input
                };
            }
            Focus::Detail if regions.detail.height == 0 => {
                self.focus = if regions.timeline.height > 0 {
                    Focus::Timeline
                } else {
                    Focus::Input
                };
            }
            _ => {}
        }
    }

    fn finish_process_preview(&mut self, discard: bool) {
        self.process_scope = None;
        if let Some(group) = self
            .active_group
            .and_then(|id| self.conversation.group_mut(id))
        {
            group.finish_process_preview(discard);
        }
    }

    fn discard_answer_preview(&mut self) {
        if let Some(id) = self.active_answer.take() {
            self.conversation.messages.retain(|m| m.id != id);
        }
        self.content_scope = None;
        if let Some(id) = self.active_group {
            self.conversation.group_mut(id);
        }
    }
    fn observe(&mut self, observation: RunObservation) {
        match observation {
            RunObservation::ProcessSnapshot { scope, messages } => {
                if self.running
                    && self.process_scope.as_ref() == Some(&scope)
                    && let Some(id) = self.active_group
                    && let Some(group) = self.conversation.group(id)
                    && group.outcome == GroupOutcome::Running
                {
                    if messages.iter().any(|message| {
                        !message.content.trim().is_empty()
                            && !group.has_process_preview(&scope, message)
                    }) {
                        self.conversation.continue_activity(id, self.active_answer);
                    }
                    let group = self.conversation.group_mut(id).unwrap();
                    group.reconcile_process_preview(&scope, &messages);
                    for message in messages {
                        group.update_process_preview(&scope, message);
                    }
                }
            }
            RunObservation::AssistantProcessMessageCommitted {
                thread_id,
                session_id,
                turn_id,
                message_id,
                content,
                ..
            } => {
                if !self.running
                    || thread_id.as_str() != self.thread_id
                    || session_id.as_str() != self.session_id
                    || self.active_turn_id.is_some_and(|active| active != turn_id)
                {
                    return;
                }
                let Some(id) = self.active_group else {
                    return;
                };
                let Some(group) = self.conversation.group(id) else {
                    return;
                };
                if group.outcome != GroupOutcome::Running
                    || group.turn_id.is_some_and(|turn| turn != turn_id.value())
                {
                    return;
                }
                if !content.trim().is_empty() && !group.has_process_message(&message_id) {
                    self.conversation.continue_activity(id, self.active_answer);
                }
                let group = self.conversation.group_mut(id).unwrap();
                group.turn_id = Some(turn_id.value());
                group.add_process_message(message_id, content);
                self.active_turn_id = Some(turn_id);
            }
            RunObservation::UserMessageRecorded {
                thread_id,
                session_id,
                turn_id,
                input_id,
                content,
            } => {
                self.record_user_message(
                    thread_id.as_str(),
                    session_id.as_str(),
                    turn_id,
                    input_id,
                    content,
                );
            }
            RunObservation::AssistantMessageCommitted {
                thread_id,
                session_id,
                turn_id,
                step_id,
                content,
            } => {
                self.commit_answer(
                    thread_id.as_str(),
                    session_id.as_str(),
                    turn_id,
                    step_id,
                    content,
                );
            }
            RunObservation::TurnFinishing { .. } => {}
            RunObservation::ContentStarted(scope) => {
                if !self.running
                    || scope.thread_id.as_str() != self.thread_id
                    || scope.session_id.as_str() != self.session_id
                    || self
                        .active_group
                        .and_then(|id| self.conversation.group(id))
                        .is_none_or(|g| g.turn_id != Some(scope.turn_id.value()))
                {
                    return;
                }
                if self.last_content_scope.as_ref().is_some_and(|old| {
                    (old.step_id.value(), old.attempt) >= (scope.step_id.value(), scope.attempt)
                }) {
                    return;
                }
                self.discard_answer_preview();
                self.finish_process_preview(true);
                self.process_scope = Some(scope.clone());
                self.last_content_scope = Some(scope.clone());
                self.content_scope = Some(scope);
            }
            RunObservation::ContentSnapshot { scope, text } => {
                if self.running && self.content_scope.as_ref() == Some(&scope) {
                    if text.is_empty() {
                        if let Some(id) = self.active_answer.take() {
                            self.conversation.messages.retain(|m| m.id != id);
                        }
                    } else {
                        self.show_answer_preview(&text);
                    }
                    if let Some(id) = self.active_group {
                        self.conversation.group_mut(id);
                    }
                }
            }
            RunObservation::ContentWithdrawn(scope) => {
                if self.content_scope.as_ref() == Some(&scope) {
                    self.discard_answer_preview();
                }
            }

            RunObservation::Trace(record) => {
                if self.running
                    && record.session_id().as_str() == self.session_id
                    && self
                        .active_group
                        .and_then(|id| self.conversation.group(id))
                        .is_none_or(|group| {
                            group
                                .turn_id
                                .is_none_or(|turn| turn == record.turn_id().value())
                        })
                {
                    match record.event() {
                        TraceEvent::ModelRetryScheduled { .. } => {
                            self.discard_answer_preview();
                            self.finish_process_preview(true);
                        }
                        TraceEvent::ModelReturnedToolCalls { .. } => {
                            self.discard_answer_preview();
                            self.process_scope = None;
                        }
                        TraceEvent::ModelReturnedFinalAnswer => {
                            self.content_scope = None;
                            self.process_scope = None;
                        }
                        TraceEvent::ModelFailed { .. }
                        | TraceEvent::TurnCompleted
                        | TraceEvent::TurnCancelled
                        | TraceEvent::TurnFailed { .. } => {
                            self.content_scope = None;
                            self.finish_process_preview(false);
                        }
                        _ => {}
                    }
                    self.active_turn_id = Some(record.turn_id());
                    self.activity.observe(record.event());
                    if let Some(id) = self.active_group {
                        let group = self.conversation.group_mut(id).unwrap();
                        if group.turn_id.is_none() {
                            group.turn_id = Some(record.turn_id().value());
                        }
                        if group.turn_id == Some(record.turn_id().value())
                            && let Some(call_id) = trace_call_id(record.event())
                            && let Some(ActivityNode::Tool(tool))=group.nodes.iter_mut().map(|node| &mut node.content).find(|node|matches!(node,ActivityNode::Tool(tool) if tool.call_id==call_id)) {tool.observe(record.event());}
                    }
                }
                self.observe_context(record.event());
                let call_id = trace_call_id(record.event())
                    .map(|call| (record.session_id().as_str().to_owned(), call));
                self.timeline.push(TimelineItem {
                    summary: Some(format!("实时 · {}", timeline::summarize(record.event()),)),
                    label: format!("实时 {}", format_trace(&record)),
                    call_id,
                });
                if self.timeline_follow {
                    self.selected_timeline = Some(self.timeline.len() - 1);
                } else {
                    self.timeline_unread = self.timeline_unread.saturating_add(1);
                }
            }
            RunObservation::ToolInvocation {
                turn_id,
                call_id,
                tool_name,
                arguments,
                ..
            } => {
                if let Some(id) = self.active_group {
                    let group = self.conversation.group_mut(id).unwrap();
                    if group.turn_id.is_none() {
                        group.turn_id = Some(turn_id.value());
                    }
                    if group.turn_id != Some(turn_id.value())
                        || group.outcome != GroupOutcome::Running
                    {
                        return;
                    }
                    if !group.nodes.iter().any(|node| matches!(&node.content, ActivityNode::Tool(tool) if tool.call_id == call_id.value())) {
                        self.conversation.continue_activity(id, self.active_answer);
                    }
                    let group = self.conversation.group_mut(id).unwrap();
                    group.add_tool(call_id.value());
                }
                let detail = self
                    .conversation
                    .tools
                    .entry((self.session_id.clone(), call_id.value()))
                    .or_default();
                detail.tool_name = tool_name;
                detail.arguments = Some(arguments);
            }
            RunObservation::ToolOutput {
                turn_id,
                call_id,
                content,
                is_error,
                ..
            } => {
                if let Some(id) = self.active_group {
                    let group = self.conversation.group_mut(id).unwrap();
                    if group.turn_id != Some(turn_id.value())
                        || group.outcome != GroupOutcome::Running
                    {
                        return;
                    }
                }
                let detail = self
                    .conversation
                    .tools
                    .entry((self.session_id.clone(), call_id.value()))
                    .or_default();
                detail.output = Some(content);
                detail.is_error = is_error;
            }
        }
    }

    fn observe_context(&mut self, event: &TraceEvent) {
        match event {
            TraceEvent::ContextTokensMeasured {
                tokens,
                input_capacity_tokens,
                threshold_tokens,
                source,
            } => {
                let phase = context_phase(*tokens, *threshold_tokens);
                self.context_gauge = Some(ContextGauge {
                    tokens: *tokens,
                    input_capacity_tokens: *input_capacity_tokens,
                    threshold_tokens: *threshold_tokens,
                    source: *source,
                    phase,
                });
            }
            TraceEvent::CompactionStarted { .. } => {
                if let Some(gauge) = self.context_gauge.as_mut() {
                    gauge.phase = ContextGaugePhase::Compacting;
                }
            }
            TraceEvent::CompactionSucceeded {
                after_tokens,
                checkpoint_sequence,
                ..
            } => {
                let text = format!(
                    "---------------- 历史已压缩 · checkpoint #{checkpoint_sequence} ----------------"
                );
                if let Some(id) = self.active_group.filter(|_| self.running) {
                    self.conversation.continue_activity(id, self.active_answer);
                    self.conversation
                        .group_mut(id)
                        .unwrap()
                        .push_node(ActivityNode::Checkpoint(text));
                } else {
                    self.conversation.push(text);
                }
                if let Some(gauge) = self.context_gauge.as_mut() {
                    if let Some(tokens) = after_tokens {
                        gauge.tokens = *tokens;
                    }
                    gauge.source = ContextTokenSource::Estimated;
                    gauge.phase = ContextGaugePhase::Normal;
                }
            }
            TraceEvent::CompactionFailed { .. } => {
                if let Some(gauge) = self.context_gauge.as_mut() {
                    gauge.phase = ContextGaugePhase::CompactionFailed;
                }
            }
            _ => {}
        }
    }

    fn select_previous_timeline(&mut self) {
        if let Some(selected) = self.selected_timeline {
            self.select_timeline(selected.saturating_sub(1));
        }
    }

    fn select_next_timeline(&mut self) {
        if self.timeline.is_empty() {
            return;
        }
        self.select_timeline(
            self.selected_timeline
                .map(|selected| (selected + 1).min(self.timeline.len() - 1))
                .unwrap_or(0),
        );
    }

    fn select_timeline(&mut self, index: usize) {
        self.timeline_follow = false;
        if self.selected_timeline != Some(index) {
            self.selected_timeline = Some(index);
            self.detail_scroll.jump_to_start();
        }
    }

    fn timeline_to_latest(&mut self) {
        self.timeline_follow = true;
        self.timeline_unread = 0;
        self.selected_timeline = self.timeline.len().checked_sub(1);
        self.detail_scroll.jump_to_start();
        self.timeline_latest_region = Rect::default();
    }

    fn selected_detail(&self) -> Option<&ToolDetail> {
        let call_id = self
            .selected_timeline
            .and_then(|selected| self.timeline.get(selected))?
            .call_id
            .as_ref()?;
        self.conversation.tools.get(call_id)
    }
}

fn help_height(terminal_height: u16) -> u16 {
    if terminal_height >= 16 {
        3
    } else if terminal_height >= 12 {
        2
    } else {
        1
    }
}

fn draw(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    if let Some(popup) = &mut state.sessions {
        popup.area = Rect::default();
    }
    state.input_region = Rect::default();
    state.observation_toggle = Rect::default();
    state.observation_auto = Rect::default();
    if frame.area().width < 12 || frame.area().height < 9 {
        state.body_area = Rect::default();
        state.update_regions();
        state.scroll_drag = None;
        frame.render_widget(Paragraph::new("Resize terminal (min 12 x 9)"), frame.area());
        if let Some(management) = state.management.as_mut() {
            modal::dim(frame);
            management.draw(frame);
        }
        return;
    }
    frame.render_widget(
        Block::default().style(Style::default().fg(theme::TEXT).bg(theme::BACKGROUND)),
        frame.area(),
    );
    let help_lines = help_height(frame.area().height);
    let input_lines = if state.running && !state.steering_enabled {
        1
    } else {
        state
            .input
            .rows(frame.area().width.saturating_sub(6) as usize)
            .len()
            .min(5)
    }
    .min(usize::from(
        frame.area().height.saturating_sub(6 + help_lines).max(1),
    )) as u16;
    let feedback_height = composer_feedback_lines(state, frame.area().width.saturating_sub(6))
        .len()
        .min(4)
        .min(frame.area().height.saturating_sub(8) as usize) as u16;
    let dock_width = frame.area().width;
    let model_width = compact_model_label(
        state.model_presentation.as_ref(),
        dock_width.saturating_sub(4),
    )
    .width() as u16;
    // Share the bottom row only when both columns remain readable. The model
    // stays anchored to the composer; queue growth consumes conversation space.
    let shared_dock =
        state.model_access_notice.is_none() && dock_width >= model_width.saturating_add(40);
    let pending_width = if shared_dock {
        dock_width.saturating_sub(model_width + 8)
    } else {
        dock_width.saturating_sub(6)
    };
    let pending_lines = state.pending_lines(pending_width);
    let model_height = 1 + u16::from(state.model_access_notice.is_some());
    let dock_height = if shared_dock {
        (pending_lines.len() as u16).max(model_height)
    } else {
        pending_lines.len() as u16 + model_height
    };
    let sections = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(dock_height),
        Constraint::Length(input_lines + 2 + feedback_height),
        Constraint::Length(help_lines),
    ])
    .split(frame.area());
    draw_header(frame, sections[0], state);
    draw_body(frame, sections[1], state);
    let dock = sections[2];
    let model_height = model_height.min(dock.height);
    let model_area = Rect::new(
        dock.x,
        dock.bottom().saturating_sub(model_height),
        dock.width,
        model_height,
    );
    let pending_height = if shared_dock {
        dock.height
    } else {
        dock.height.saturating_sub(model_height)
    };
    frame.render_widget(
        Paragraph::new(pending_lines.join("\n")).style(Style::default().fg(theme::WARNING)),
        Rect::new(dock.x + 4, dock.y, pending_width, pending_height),
    );
    if model_height > 0 {
        draw_model_summary(frame, model_area, state);
    }
    state.input_region = sections[3];
    draw_input(frame, sections[3], state);
    draw_help(frame, sections[4], state);
    if let Some(management) = state.management.as_mut() {
        modal::dim(frame);
        management.draw(frame);
    } else if state.models.is_some() {
        draw_models(frame, state);
    } else if state.sessions.is_some() {
        draw_sessions(frame, state);
    } else {
        draw_slash_suggestions(frame, sections[3], state);
    }
}

fn draw_models(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let popup = state.models.as_mut().unwrap();
    let screen = frame.area();
    let width = screen.width.saturating_sub(2).min(90);
    let height = screen.height.saturating_sub(2).min(18);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = Block::default()
        .title("模型配置 · ↑↓选择 Enter确认 Esc返回")
        .borders(Borders::ALL)
        .style(Style::default().fg(theme::TEXT).bg(theme::PANEL));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let rows = Layout::vertical([
        Constraint::Length(
            inner
                .height
                .saturating_sub(4)
                .min(state.model_profiles.len() as u16)
                .max(1),
        ),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let items = state
        .model_profiles
        .iter()
        .map(|item| {
            ListItem::new(format!(
                "{} {}{}",
                if item.current { "●" } else { " " },
                item.profile_name,
                if item.unavailable_reason.is_some() {
                    " · 不可用"
                } else {
                    ""
                }
            ))
        })
        .collect::<Vec<_>>();
    let mut selection = ListState::default().with_selected(Some(popup.selected));
    frame.render_stateful_widget(
        List::new(items).highlight_style(Style::default().bg(theme::SELECTED)),
        rows[0],
        &mut selection,
    );
    let detail = state
        .model_profiles
        .get(popup.selected)
        .map(|item| {
            format!(
                "{}\n{}",
                item.model_identity
                    .replace(" / ", "\n")
                    .replace(" · ", "\n"),
                item.unavailable_reason
                    .as_deref()
                    .unwrap_or(if item.current {
                        "当前模型；确认不会创建新会话"
                    } else {
                        "切换后保留历史与草稿"
                    })
            )
        })
        .unwrap_or_else(|| "未配置模型".to_owned());
    let detail = popup
        .error
        .as_ref()
        .map_or(detail.clone(), |error| format!("{error}\n\n{detail}"));
    let detail_lines = wrap_conversation(&detail, rows[1].width);
    popup.detail_max_scroll = detail_lines
        .len()
        .saturating_sub(usize::from(rows[1].height))
        .min(usize::from(u16::MAX)) as u16;
    popup.detail_scroll = popup.detail_scroll.min(popup.detail_max_scroll);
    frame.render_widget(
        Paragraph::new(detail_lines.join("\n"))
            .wrap(ratatui::widgets::Wrap { trim: false })
            .scroll((popup.detail_scroll, 0)),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new(if rows[2].width < 30 {
            "↑↓ Enter Esc · PgDn"
        } else {
            "↑↓ 选择 · Enter 确认 · Esc 返回 · PgUp/PgDn 阅读详情"
        })
        .style(Style::default().fg(theme::MUTED)),
        rows[2],
    );
}

fn draw_slash_suggestions(frame: &mut ratatui::Frame<'_>, input_area: Rect, state: &TuiState) {
    let suggestions = state.slash_suggestions();
    if suggestions.is_empty() {
        return;
    }
    let width = input_area.width.min(60);
    let item_lines = if width >= 42 { 1 } else { 2 };
    let height = (suggestions.len() as u16 * item_lines + 2)
        .min(9)
        .min(input_area.y);
    if height < 3 {
        return;
    }
    let area = Rect::new(
        input_area.x,
        input_area.y.saturating_sub(height),
        width,
        height,
    );
    let items = suggestions
        .iter()
        .map(|command| {
            let available = width.saturating_sub(4);
            let name_style = Style::default().fg(theme::ACCENT);
            let description_style = Style::default().fg(theme::MUTED);
            let lines = if item_lines == 1 {
                vec![Line::from(vec![
                    Span::styled(format!("{:<12}", command.name), name_style),
                    Span::styled(
                        truncate_columns(
                            &command.description_for(&state.input.text),
                            available.saturating_sub(12),
                        ),
                        description_style,
                    ),
                ])]
            } else {
                vec![
                    Line::styled(truncate_columns(command.name, available), name_style),
                    Line::styled(
                        truncate_columns(&command.description_for(&state.input.text), available),
                        description_style,
                    ),
                ]
            };
            ListItem::new(lines)
        })
        .collect::<Vec<_>>();
    let mut list_state = ListState::default().with_selected(Some(
        state
            .slash_selection
            .min(suggestions.len().saturating_sub(1)),
    ));
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(
        List::new(items)
            .style(Style::default().fg(theme::TEXT).bg(theme::PANEL))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(theme::LINE))
                    .title_style(Style::default().fg(theme::ACCENT))
                    .title(" 命令 "),
            )
            .highlight_symbol("> ")
            .highlight_style(
                Style::default()
                    .bg(theme::SELECTED)
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
        area,
        &mut list_state,
    );
}

fn truncate_columns(text: &str, width: u16) -> String {
    if text.width() <= usize::from(width) {
        return text.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut result = String::new();
    let mut columns = 0;
    for ch in text.chars() {
        let size = UnicodeWidthChar::width(ch).unwrap_or(0);
        if columns + size > usize::from(width - 1) {
            break;
        }
        result.push(ch);
        columns += size;
    }
    result.push('…');
    result
}

fn draw_sessions(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let popup = state.sessions.as_mut().expect("session popup is open");
    let area = centered_rect(80, 75, frame.area());
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .style(Style::default().fg(theme::TEXT).bg(theme::PANEL))
        .border_style(Style::default().fg(theme::LINE))
        .title(if popup.delete_armed {
            " 会话 · 确认删除 "
        } else if popup.rename.is_some() {
            " 会话 · 重命名 "
        } else {
            " 会话 "
        })
        .title_bottom(if popup.delete_armed {
            " 再按 Ctrl+D 删除（不可恢复） · Esc 取消 "
        } else if popup.rename.is_some() {
            " Enter保存 · 空标题恢复默认 · Esc取消 "
        } else if area.width >= 78 {
            " 输入搜索 · ↑↓选择 · Enter打开 · Ctrl+R改名 · Ctrl+D删除 · Esc返回 "
        } else {
            " Enter打开 · Ctrl+R改名 · Ctrl+D删除 · Esc返回 "
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let feedback = [popup.feedback.as_deref(), popup.list_error.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
    let feedback_lines = if feedback.is_empty() {
        Vec::new()
    } else {
        wrap_conversation(&feedback, inner.width)
    };
    let feedback_height = (feedback_lines.len() as u16).min(inner.height.saturating_sub(3).min(4));
    let feedback_area = Rect::new(
        inner.x,
        inner.bottom().saturating_sub(feedback_height),
        inner.width,
        feedback_height,
    );
    popup.feedback_max_scroll = feedback_lines
        .len()
        .saturating_sub(feedback_height as usize)
        .min(u16::MAX as usize) as u16;
    popup.feedback_scroll = popup.feedback_scroll.min(popup.feedback_max_scroll);
    frame.render_widget(
        Paragraph::new(feedback_lines.join("\n"))
            .style(Style::default().fg(theme::ERROR))
            .scroll((popup.feedback_scroll, 0)),
        feedback_area,
    );
    if popup.feedback_max_scroll > 0 && inner.height > feedback_height {
        frame.render_widget(
            Paragraph::new("PgUp/PgDn 阅读提示").style(Style::default().fg(theme::MUTED)),
            Rect::new(inner.x, feedback_area.y.saturating_sub(1), inner.width, 1),
        );
    }
    popup.area = Rect::new(
        inner.x,
        inner.y.saturating_add(2),
        inner.width,
        inner
            .height
            .saturating_sub(2 + feedback_height + u16::from(popup.feedback_max_scroll > 0)),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    // Keep the editable cursor visible while horizontally scrolling a single line.
    let search_area = Rect::new(inner.x, inner.y, inner.width, 1);
    let (prefix, editor) = match &popup.rename {
        Some(rename) => ("标题: ", &rename.editor),
        None => ("搜索: ", &popup.query),
    };
    let available = usize::from(inner.width).saturating_sub(prefix.width());
    let mut start = 0;
    while start < editor.cursor_byte
        && editor.text[start..editor.cursor_byte].width() >= available.max(1)
    {
        start += editor.text[start..].chars().next().unwrap().len_utf8();
    }
    let visible = truncate_columns(&editor.text[start..], available as u16);
    frame.render_widget(Paragraph::new(format!("{prefix}{visible}")), search_area);
    if !popup.delete_armed && available > 0 {
        let x = inner.x + (prefix.width() + editor.text[start..editor.cursor_byte].width()) as u16;
        frame.set_cursor_position((x.min(inner.right().saturating_sub(1)), inner.y));
    }
    if popup.area.height == 0 {
        return;
    }
    let items = popup
        .filtered
        .iter()
        .map(|index| {
            let item = &popup.items[*index];
            let suffix = if item.current {
                "当前 · "
            } else if !item.available {
                "不可恢复 · "
            } else {
                ""
            };
            let color = if item.current {
                theme::ACCENT
            } else if !item.available {
                theme::ERROR
            } else {
                theme::TEXT
            };
            ListItem::new(vec![
                Line::styled(
                    truncate_columns(&item.label, inner.width.saturating_sub(2)),
                    Style::default().fg(color),
                ),
                Line::styled(
                    truncate_columns(
                        &format!("{suffix}{}", item.detail),
                        inner.width.saturating_sub(2),
                    ),
                    Style::default().fg(theme::MUTED),
                ),
            ])
        })
        .collect::<Vec<_>>();
    let mut list_state =
        ListState::default().with_selected((!popup.filtered.is_empty()).then_some(popup.selected));
    frame.render_stateful_widget(
        List::new(items).highlight_symbol("> ").highlight_style(
            Style::default()
                .bg(theme::SELECTED)
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        popup.area,
        &mut list_state,
    );
    popup.offset = list_state.offset();
    if popup.filtered.is_empty() {
        frame.render_widget(
            Paragraph::new(if popup.items.is_empty() {
                "暂无历史会话，Esc 返回后输入问题即可开始"
            } else {
                "没有匹配的会话，修改搜索或按 Esc 清空"
            })
            .style(Style::default().fg(theme::MUTED)),
            popup.area,
        );
    }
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

fn contains(area: Rect, column: u16, row: u16) -> bool {
    column >= area.x
        && column < area.x.saturating_add(area.width)
        && row >= area.y
        && row < area.y.saturating_add(area.height)
}

fn draw_header(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    state.observation_toggle = Rect::default();
    state.observation_auto = Rect::default();
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::BACKGROUND)),
        area,
    );
    if area.height == 0 {
        return;
    }
    let columns = Layout::horizontal([
        Constraint::Percentage(33),
        Constraint::Percentage(34),
        Constraint::Percentage(33),
    ])
    .split(Rect::new(area.x, area.y, area.width, 1));
    let context = context_summary(state, columns[1].width);
    let context_color = if state
        .context_gauge
        .is_some_and(|gauge| gauge.phase != ContextGaugePhase::Normal)
    {
        theme::WARNING
    } else {
        theme::MUTED
    };
    frame.render_widget(
        Paragraph::new(context)
            .alignment(Alignment::Center)
            .style(Style::default().fg(context_color)),
        columns[1],
    );
    let mode = match state.observation_mode {
        ObservationMode::Auto => "自动",
        ObservationMode::Hidden => "隐藏",
        ObservationMode::Open => "打开",
    };
    let controls = format!("[观察:{mode} F2]");
    let controls_width = controls.width() as u16;
    let control_space = controls_width + 9;
    let brand_width = columns[0].width.saturating_sub(2);
    let short = state
        .repository_root
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&state.repository_root);
    let brand = if brand_width > 22 {
        format!("CodebaseAgent / {short}")
    } else {
        "CodebaseAgent".to_owned()
    };
    frame.render_widget(
        Paragraph::new(brand).style(
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Rect::new(columns[0].x + 2, area.y, brand_width, 1),
    );
    if columns[2].width >= control_space + 2 {
        state.observation_toggle =
            Rect::new(area.right() - control_space - 1, area.y, controls_width, 1);
        state.observation_auto = Rect::new(area.right() - 7, area.y, 6, 1);
        frame.render_widget(
            Paragraph::new(controls).style(Style::default().fg(theme::ACCENT)),
            state.observation_toggle,
        );
        frame.render_widget(
            Paragraph::new("[自动]").style(Style::default().fg(theme::MUTED)),
            state.observation_auto,
        );
    } else if columns[2].width >= 5 {
        state.observation_toggle = Rect::new(area.right() - 5, area.y, 4, 1);
        frame.render_widget(
            Paragraph::new("[F2]").style(Style::default().fg(theme::ACCENT)),
            state.observation_toggle,
        );
    }
}

fn metadata_text(state: &TuiState) -> String {
    let identity = if state.thread_id == "new" && state.session_id == "not-started" {
        "New conversation (not created yet)".to_owned()
    } else {
        format!("Thread: {}\nSession: {}", state.thread_id, state.session_id)
    };
    let context = state
        .context_gauge
        .map_or_else(|| "Context: not measured".to_owned(), format_context_gauge);
    let guidance = context_guidance(state.context_gauge).unwrap_or("");
    format!(
        "运行状态: {}\n输入反馈: {}\nRepository: {}\nModel: {}\n配置状态: {}\n{identity}\n{context}\n{guidance}\n执行中：已开始且尚未结束的工具调用。",
        state.activity.label(),
        composer_feedback_text(state).unwrap_or_else(|| "无".to_owned()),
        state.repository_root,
        state.model_identity,
        state
            .configuration_details
            .as_deref()
            .unwrap_or("当前快照有效")
    )
}

fn context_summary(state: &TuiState, width: u16) -> String {
    state
        .context_gauge
        .map(|gauge| {
            let percentage =
                100.0 * gauge.tokens as f64 / gauge.input_capacity_tokens.max(1) as f64;
            let values = format!(
                "Context {} / {} | {percentage:.1}%",
                format_tokens(gauge.tokens),
                format_tokens(gauge.input_capacity_tokens)
            );
            let phase = match gauge.phase {
                ContextGaugePhase::Normal => {
                    return [
                        values,
                        format!("Context {percentage:.1}%"),
                        format!("{percentage:.1}%"),
                    ]
                    .into_iter()
                    .find(|text| text.width() <= usize::from(width))
                    .unwrap_or_else(|| format!("{percentage:.0}%"));
                }
                ContextGaugePhase::Approaching => "接近阈值",
                ContextGaugePhase::AtThreshold => "达到阈值",
                ContextGaugePhase::Compacting => "压缩中",
                ContextGaugePhase::CompactionFailed => "压缩失败",
            };
            [
                format!("{phase} | {values}"),
                values,
                format!("{phase} | {percentage:.1}%"),
                phase.to_owned(),
            ]
            .into_iter()
            .find(|text| text.width() <= usize::from(width))
            .unwrap_or_else(|| phase.to_owned())
        })
        .unwrap_or_else(|| "Context: 未测量".to_owned())
}

fn compact_model_label(
    presentation: Option<&crate::app_config::ModelPresentation>,
    width: u16,
) -> String {
    if width == 0 {
        return String::new();
    }
    let Some(model) = presentation else {
        return truncate_columns("未选模型", width);
    };
    let policy = match &model.reasoning {
        codebase_agent::ReasoningPolicy::Off => "思考关".to_owned(),
        codebase_agent::ReasoningPolicy::ServiceDefault => "思考默认".to_owned(),
        codebase_agent::ReasoningPolicy::Enabled { effort: None } => "思考开".to_owned(),
        codebase_agent::ReasoningPolicy::Enabled {
            effort: Some(effort),
        } => format!("思考{effort}"),
    };
    if usize::from(width) <= policy.width() + 3 {
        return truncate_columns(&policy, width);
    }
    format!(
        "{} · {policy}",
        truncate_columns(&model.name, width.saturating_sub(policy.width() as u16 + 3))
    )
}

fn draw_model_summary(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let available = area.width.saturating_sub(4);
    if let Some(notice) = state.model_access_notice {
        let text = notice.label(available);
        frame.render_widget(
            Paragraph::new(text)
                .alignment(Alignment::Right)
                .style(Style::default().fg(theme::WARNING)),
            Rect::new(area.x + 2, area.y, available, 1),
        );
    }
    let model = compact_model_label(state.model_presentation.as_ref(), available);
    let width = (model.width() as u16).min(available);
    frame.render_widget(
        Paragraph::new(model).style(Style::default().fg(theme::MUTED)),
        Rect::new(
            area.right().saturating_sub(width + 2),
            area.bottom().saturating_sub(1),
            width,
            1,
        ),
    );
}

fn context_guidance(gauge: Option<ContextGauge>) -> Option<&'static str> {
    matches!(
        gauge.map(|value| value.phase),
        Some(ContextGaugePhase::Approaching | ContextGaugePhase::AtThreshold)
    )
    .then_some("auto-compaction will run at threshold; /new starts empty")
}

fn format_context_gauge(gauge: ContextGauge) -> String {
    let percentage = if gauge.input_capacity_tokens == 0 {
        0.0
    } else {
        gauge.tokens as f64 * 100.0 / gauge.input_capacity_tokens as f64
    };
    format!(
        "Context {} / {} input · {percentage:.1}% · compact at {} · {:?} · {:?}",
        format_tokens(gauge.tokens),
        format_tokens(gauge.input_capacity_tokens),
        format_tokens(gauge.threshold_tokens),
        gauge.source,
        gauge.phase,
    )
}

fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}K", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

#[cfg(test)]
fn conversation_lines(entries: &[String], width: u16) -> Vec<ConversationLine> {
    let conversation = Conversation::from(entries.to_vec());
    let mut lines = Vec::new();
    for message in &conversation.messages {
        lines.extend(message_lines(message, width));
        if message.id + 1 < entries.len() {
            lines.push(ConversationLine {
                text: String::new(),
                spans: Vec::new(),
                position: ConversationPosition {
                    part: 0,
                    field: 0,
                    entry: message.id,
                    byte: message.source.len() + 1,
                },
                presentation: MessagePresentation::Plain,
            });
        }
    }
    lines
}

fn message_lines(message: &DisplayMessage, width: u16) -> Vec<ConversationLine> {
    let mut lines = Vec::new();
    let entry = message.id;
    let text = &message.source;
    let presentation = message.presentation;
    if matches!(message.format, ContentFormat::Markdown)
        && text[..message.body_start].ends_with('\n')
    {
        let label = text[..message.body_start].trim_end_matches('\n');
        let displayed_label = match message.delivery {
            DeliveryState::Preview => format!("{label} (生成中 · 未交付)"),
            DeliveryState::Audit if !label.contains("not delivered") => format!("{label} (未交付)"),
            _ => label.to_owned(),
        };
        let mut label_message = DisplayMessage {
            elapsed_ms: None,
            activity: None,
            id: entry,
            revision: message.revision,
            source: displayed_label,
            presentation,
            body_start: label.len(),
            delivery: message.delivery,
            format: ContentFormat::Plain,
        };
        label_message.presentation = MessagePresentation::Plain;
        let mut label_lines = message_lines(&label_message, width);
        for line in &mut label_lines {
            line.presentation = presentation;
            line.position.byte = line.position.byte.min(label.len());
        }
        lines.extend(label_lines);
        lines.push(ConversationLine {
            text: String::new(),
            spans: Vec::new(),
            position: ConversationPosition {
                part: 0,
                field: 0,
                entry,
                byte: label.len(),
            },
            presentation,
        });
        for line in markdown::render(&text[message.body_start..], width) {
            lines.push(ConversationLine {
                text: line
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect(),
                position: ConversationPosition {
                    part: 0,
                    field: 0,
                    entry,
                    byte: message.body_start + line.byte,
                },
                presentation,
                spans: line.spans,
            });
        }
        if let Some(elapsed_ms) = message.elapsed_ms {
            elapsed::append_footer(&mut lines, message, width, elapsed_ms);
        }
        return lines;
    }
    let width = if matches!(
        presentation,
        MessagePresentation::User | MessagePresentation::Error
    ) {
        width.saturating_sub(2).max(1)
    } else {
        width
    };
    let mut byte = 0;
    for logical_line in text.split('\n') {
        let mut start = 0;
        let mut columns = 0;
        for (index, character) in logical_line.char_indices() {
            let character_width = UnicodeWidthChar::width(character).unwrap_or(0);
            if index > start && columns + character_width > usize::from(width) {
                lines.push(ConversationLine {
                    spans: Vec::new(),
                    text: logical_line[start..index].to_owned(),
                    position: ConversationPosition {
                        part: 0,
                        field: 0,
                        entry,
                        byte: byte + start,
                    },
                    presentation,
                });
                start = index;
                columns = 0;
            }
            columns += character_width;
        }
        lines.push(ConversationLine {
            spans: Vec::new(),
            text: logical_line[start..].to_owned(),
            position: ConversationPosition {
                part: 0,
                field: 0,
                entry,
                byte: byte + start,
            },
            presentation,
        });
        if byte == 0
            && matches!(
                presentation,
                MessagePresentation::User
                    | MessagePresentation::Agent
                    | MessagePresentation::Error
                    | MessagePresentation::System
            )
        {
            lines.push(ConversationLine {
                spans: Vec::new(),
                text: String::new(),
                position: ConversationPosition {
                    part: 0,
                    field: 0,
                    entry,
                    byte: logical_line.len(),
                },
                presentation,
            });
        }
        byte += logical_line.len() + 1;
    }
    lines
}

fn update_conversation_viewport(state: &mut TuiState) {
    let conversation = state.regions.conversation;
    if conversation.width <= 4 || conversation.height <= 2 {
        return;
    }
    let cache = &mut state.conversation_layout;
    let viewport = &mut state.conversation_scroll;
    if viewport.follow_tail {
        cache.anchor = None;
        state.conversation_unread = 0;
    } else {
        if viewport.offset != cache.projected_offset || cache.anchor.is_none() {
            cache.anchor = cache.lines.get(viewport.offset).map(|line| line.position);
        }
        state.conversation_unread = state.conversation_unread.saturating_add(
            state
                .conversation
                .messages
                .iter()
                .enumerate()
                .filter(|(index, message)| {
                    cache.messages.get(*index).is_none_or(|cached| {
                        cached.id != message.id || cached.revision != message.revision
                    })
                })
                .count(),
        );
    }
    let content_width = conversation.width - 4;
    let changed = cache.messages.len() != state.conversation.len()
        || cache
            .messages
            .iter()
            .zip(&state.conversation.messages)
            .any(|(cached, message)| {
                cached.id != message.id || cached.revision != message.revision
            });
    if changed || cache.width != content_width {
        let previous = std::mem::take(&mut cache.messages);
        let width_changed = cache.width != content_width;
        cache.lines.clear();
        for (index, message) in state.conversation.messages.iter().enumerate() {
            let lines = if !width_changed {
                previous
                    .get(index)
                    .filter(|cached| cached.id == message.id && cached.revision == message.revision)
                    .map(|cached| cached.lines.clone())
            } else {
                None
            }
            .unwrap_or_else(|| match state.conversation.group(message.id) {
                Some(group) => group.lines(
                    message.id,
                    content_width,
                    &state.conversation.tools,
                    if state
                        .conversation
                        .is_group_segment(message.id, state.active_group)
                    {
                        Some(&state.activity)
                    } else {
                        None
                    },
                    state
                        .conversation
                        .is_group_segment(message.id, state.active_group)
                        && state.active_answer.is_some()
                        && state.running,
                ),
                None => message_lines(message, content_width),
            });
            cache.lines.extend(lines.iter().cloned());
            cache.messages.push(CachedMessageLayout {
                id: message.id,
                revision: message.revision,
                lines,
            });
            if index + 1 < state.conversation.len() && message.activity.is_none() {
                cache.lines.push(ConversationLine {
                    text: String::new(),
                    spans: Vec::new(),
                    position: ConversationPosition {
                        part: 0,
                        field: 0,
                        entry: message.id,
                        byte: message.source.len() + 1,
                    },
                    presentation: MessagePresentation::Plain,
                });
            }
        }
        cache.width = content_width;
    }
    viewport.set_dimensions(cache.lines.len(), usize::from(conversation.height - 2));
    if !viewport.follow_tail
        && let Some(anchor) = cache.anchor
    {
        // Keep the original source position across repeated reflows. Replacing
        // it with each newly rounded line start would gradually drift backwards.
        let resolved = if anchor.part > 0
            && !cache
                .lines
                .iter()
                .any(|l| l.position.entry == anchor.entry && l.position.part == anchor.part)
        {
            ConversationPosition {
                entry: anchor.entry,
                part: 0,
                field: 0,
                byte: 0,
            }
        } else if anchor.field > 0
            && !cache.lines.iter().any(|l| {
                l.position.entry == anchor.entry
                    && l.position.part == anchor.part
                    && l.position.field == anchor.field
            })
        {
            ConversationPosition {
                field: 0,
                byte: 0,
                ..anchor
            }
        } else {
            anchor
        };
        cache.anchor = Some(resolved);
        let row = cache
            .lines
            .partition_point(|line| line.position <= resolved)
            .saturating_sub(1);
        viewport.offset = row.min(viewport.max_offset);
    }
    cache.projected_offset = viewport.offset;
}

fn draw_body(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    state.latest_region = Rect::default();
    state.timeline_latest_region = Rect::default();
    state.body_area = area;
    state.update_regions();
    draw_observation_header(frame, state);
    let conversation = state.regions.conversation;
    let activity_color = activity::breathing_color(state.activity_clock.elapsed());
    if conversation.width > 0 && conversation.height > 0 {
        update_conversation_viewport(state);
        frame.render_widget(
            Paragraph::new(
                state
                    .conversation_layout
                    .lines
                    .iter()
                    .skip(state.conversation_scroll.offset)
                    .take(state.conversation_scroll.viewport_lines)
                    .map(|line| {
                        let mut rendered = conversation_display_line(line);
                        if state.running
                            && state
                                .conversation
                                .is_group_segment(line.position.entry, state.active_group)
                            && let Some(group) = state.conversation.group(line.position.entry)
                        {
                            group.animate_line(
                                line.position,
                                &mut rendered.spans,
                                &state.activity,
                                state.active_answer.is_some(),
                                activity_color,
                            );
                        }
                        if state.focus == Focus::Activity
                            && state.selected_activity
                                == Some((line.position.entry, line.position.part))
                            && line.position.field == 0
                        {
                            rendered = rendered.style(Style::default().bg(theme::SELECTED));
                        }
                        rendered
                    })
                    .collect::<Vec<_>>(),
            )
            .block(Block::default().padding(Padding::new(2, 2, 1, 1))),
            conversation,
        );
        if state.conversation.is_empty() && conversation.width > 8 && conversation.height > 4 {
            frame.render_widget(
                Paragraph::new(vec![
                    Line::styled(
                        "◇ CodebaseAgent",
                        Style::default()
                            .fg(theme::ACCENT)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Line::raw(""),
                    Line::raw("从一个问题开始，理解这份代码。"),
                    Line::raw(""),
                    Line::styled(
                        "在底部输入问题；/sessions 查看历史会话。",
                        Style::default().fg(theme::MUTED),
                    ),
                ])
                .block(Block::default().padding(Padding::new(2, 2, 1, 1))),
                conversation,
            );
        }
        let geometry = ScrollbarGeometry::new(conversation, state.conversation_scroll);
        if let Some(ScrollDrag::Conversation {
            geometry: captured, ..
        }) = state.scroll_drag
            && !geometry.is_some_and(|current| current.same_track(captured))
        {
            state.scroll_drag = None;
        }
        if let Some(geometry) = geometry {
            for row in 0..geometry.track.height {
                let symbol = if row >= geometry.thumb_start
                    && row < geometry.thumb_start + geometry.thumb_len
                {
                    "█"
                } else {
                    "│"
                };
                frame.buffer_mut()[(geometry.track.x, geometry.track.y + row)]
                    .set_symbol(symbol)
                    .set_fg(if symbol == "█" {
                        theme::MUTED
                    } else {
                        theme::LINE
                    });
            }
        }
        if !state.conversation_scroll.follow_tail
            && conversation.width >= 10
            && conversation.height > 2
        {
            let label = if state.conversation_unread > 0 {
                format!("[{} 条新消息 · Ctrl+End 最新]", state.conversation_unread)
            } else {
                "[Ctrl+End 最新]".to_owned()
            };
            let available = conversation.width - 2;
            let label = if label.width() <= usize::from(available) {
                label
            } else {
                "[最新]".to_owned()
            };
            let width = label.width() as u16;
            state.latest_region = Rect::new(
                conversation.right() - 1 - width,
                conversation.bottom() - 1,
                width,
                1,
            );
            frame.render_widget(
                Paragraph::new(label).style(Style::default().fg(theme::ACCENT).bg(theme::SELECTED)),
                state.latest_region,
            );
        }
    }
    let right = [state.regions.timeline, state.regions.detail];
    if right[0].width > 0 && right[0].height > 0 {
        let footer = if state.detail_expanded {
            "时间线 Enter · 收起详情"
        } else {
            "时间线 Enter · 展开详情"
        };
        let inset_footer = right[0].height >= 6;
        let block = Block::default()
            .borders(if inset_footer {
                Borders::TOP | Borders::LEFT
            } else {
                Borders::TOP | Borders::BOTTOM | Borders::LEFT
            })
            .padding(Padding::new(0, 1, 0, if inset_footer { 3 } else { 0 }))
            .border_style(focused_border(state.focus == Focus::Timeline))
            .title_style(Style::default().fg(theme::MUTED))
            .title(" 观察记录 ");
        let block = if inset_footer {
            block
        } else {
            block.title_bottom(format!(" {footer} "))
        };
        let items = state
            .timeline
            .iter()
            .map(|item| {
                ListItem::new(timeline::display(
                    item,
                    &state.conversation.tools,
                    right[0].width.saturating_sub(4),
                ))
            })
            .collect::<Vec<_>>();
        state.timeline_list.select(state.selected_timeline);
        frame.render_stateful_widget(
            List::new(items)
                .style(Style::default().fg(theme::MUTED).bg(theme::PANEL))
                .block(block)
                .highlight_symbol("› ")
                .highlight_style(
                    Style::default()
                        .bg(theme::SELECTED)
                        .fg(theme::TEXT)
                        .add_modifier(Modifier::BOLD),
                ),
            right[0],
            &mut state.timeline_list,
        );
        if inset_footer {
            frame.render_widget(
                Paragraph::new("─".repeat(usize::from(right[0].width.saturating_sub(4))))
                    .style(Style::default().fg(theme::LINE).bg(theme::PANEL)),
                Rect::new(
                    right[0].x + 2,
                    right[0].bottom() - 3,
                    right[0].width.saturating_sub(4),
                    1,
                ),
            );
            frame.render_widget(
                Paragraph::new(footer).style(Style::default().fg(theme::MUTED).bg(theme::PANEL)),
                Rect::new(
                    right[0].x + 2,
                    right[0].bottom() - 2,
                    right[0].width.saturating_sub(4),
                    1,
                ),
            );
        }
        if state.timeline.is_empty() && timeline_content_height(right[0]) >= 2 {
            frame.render_widget(
                Paragraph::new("当前会话暂无执行事件。").style(Style::default().fg(theme::MUTED)),
                Rect::new(
                    right[0].x + 2,
                    right[0].y + 2,
                    right[0].width.saturating_sub(4),
                    1,
                ),
            );
        }
    }
    if right[1].width == 0 || right[1].height == 0 {
        draw_timeline_latest(frame, state);
        return;
    }
    let details = if !state.detail_expanded {
        "Select a tool event and press Enter to expand its local details.".to_owned()
    } else if let Some(detail) = state.selected_detail() {
        let (session, call) = state.timeline[state.selected_timeline.unwrap()]
            .call_id
            .as_ref()
            .unwrap();
        format!(
            "Session: {session}\nCall: {call}\ntool: {}\narguments:\n{}\n\noutput{}:\n{}",
            detail.tool_name,
            detail.arguments.as_deref().unwrap_or("<pending>"),
            if detail.is_error { " (error)" } else { "" },
            detail.output.as_deref().unwrap_or("<pending>")
        )
    } else {
        state
            .selected_timeline
            .and_then(|index| state.timeline.get(index))
            .map_or_else(
                || "尚未选择记录。".to_owned(),
                |item| {
                    if item.summary.is_none() {
                        format!("记录: {}\n\n此记录没有工具正文。", item.label)
                    } else {
                        "此记录没有工具正文。".to_owned()
                    }
                },
            )
    };
    let details = if let Some(item) = state
        .selected_timeline
        .and_then(|index| state.timeline.get(index))
        && let Some(summary) = &item.summary
    {
        if item.call_id.is_some() {
            format!("{details}\n\n摘要: {summary}\n完整记录: {}", item.label)
        } else {
            format!("{summary}\n完整记录: {}\n\n{details}", item.label)
        }
    } else {
        details
    };
    let wrapped_details = wrap_conversation(&details, right[1].width.saturating_sub(2));
    state.detail_scroll.set_dimensions(
        wrapped_details.len(),
        usize::from(right[1].height.saturating_sub(2)),
    );
    frame.render_widget(
        Paragraph::new(
            wrapped_details
                .into_iter()
                .skip(state.detail_scroll.offset)
                .take(state.detail_scroll.viewport_lines)
                .map(|text| {
                    let style = if text.starts_with("tool:")
                        || text == "arguments:"
                        || text.starts_with("output") && text.ends_with(':')
                    {
                        Style::default()
                            .fg(if text == "output (error):" {
                                theme::ERROR
                            } else {
                                theme::ACCENT
                            })
                            .add_modifier(Modifier::BOLD)
                    } else if text.starts_with("Session:") || text.starts_with("Call:") {
                        Style::default().fg(theme::MUTED)
                    } else {
                        Style::default().fg(theme::TEXT)
                    };
                    Line::styled(text, style)
                })
                .collect::<Vec<_>>(),
        )
        .block(
            Block::default()
                .borders(Borders::TOP | Borders::BOTTOM | Borders::LEFT)
                .padding(Padding::new(0, 1, 0, 0))
                .border_style(focused_border(state.focus == Focus::Detail))
                .title_style(Style::default().fg(theme::MUTED))
                .title(" 详情 · Enter 返回 "),
        )
        .style(Style::default().fg(theme::TEXT).bg(theme::PANEL)),
        right[1],
    );
    draw_timeline_latest(frame, state);
}

fn conversation_display_line(line: &ConversationLine) -> Line<'_> {
    if !line.spans.is_empty() {
        return Line::from(line.spans.clone());
    }
    let label = line.position.byte == 0;
    let color = match line.presentation {
        MessagePresentation::Error => theme::ERROR,
        MessagePresentation::Checkpoint | MessagePresentation::System => theme::MUTED,
        MessagePresentation::User if label => theme::MUTED,
        MessagePresentation::Agent if label => theme::ACCENT,
        _ => theme::TEXT,
    };
    let text = if label {
        match line.text.as_str() {
            "You" => "你",
            "Agent" => "◇ Agent",
            "Error" => "错误",
            "System" => "状态",
            _ => &line.text,
        }
    } else {
        &line.text
    };
    let style = Style::default().fg(color);
    let style = if label && !matches!(line.presentation, MessagePresentation::Plain) {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    };
    if matches!(
        line.presentation,
        MessagePresentation::User | MessagePresentation::Error
    ) {
        Line::from(vec![
            Span::styled(
                "│ ",
                Style::default().fg(if matches!(line.presentation, MessagePresentation::Error) {
                    theme::ERROR
                } else {
                    theme::LINE
                }),
            ),
            Span::styled(text, style),
        ])
    } else {
        Line::styled(text, style)
    }
}

fn draw_observation_header(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let area = state.observation_area;
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::PANEL)),
        area,
    );
    let content_bottom = state
        .regions
        .timeline
        .bottom()
        .max(state.regions.detail.bottom());
    frame.render_widget(
        Block::default()
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(theme::LINE)),
        Rect::new(
            area.x,
            area.y,
            area.width,
            content_bottom.saturating_sub(area.y),
        ),
    );
    if area.height < 5 {
        return;
    }
    frame.render_widget(
        Paragraph::new("观察面板").style(Style::default().fg(theme::ACCENT)),
        Rect::new(area.x + 2, area.y, area.width.saturating_sub(4), 1),
    );
    let toggle = if state.metadata_expanded {
        "[-] 会话与上下文  F3"
    } else {
        "[+] 会话与上下文  F3"
    };
    frame.render_widget(
        Paragraph::new(toggle).style(Style::default().fg(theme::MUTED)),
        state.metadata_toggle,
    );
    let meta = state.metadata_region;
    if meta.height > 0 {
        let lines = wrap_conversation(&metadata_text(state), meta.width.saturating_sub(2));
        state
            .metadata_scroll
            .set_dimensions(lines.len(), usize::from(meta.height));
        frame.render_widget(
            Paragraph::new(
                lines
                    .into_iter()
                    .skip(state.metadata_scroll.offset)
                    .take(usize::from(meta.height))
                    .map(Line::raw)
                    .collect::<Vec<_>>(),
            )
            .block(Block::default().padding(Padding::horizontal(1)))
            .style(Style::default().fg(theme::MUTED).bg(theme::PANEL)),
            meta,
        );
    }
}

fn timeline_content_height(area: Rect) -> u16 {
    area.height
        .saturating_sub(if area.height >= 6 { 4 } else { 2 })
}

fn draw_timeline_latest(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let area = if state.regions.timeline.height > 0 {
        state.regions.timeline
    } else {
        state.regions.detail
    };
    if state.timeline_follow || area.width < 10 || area.height < 3 {
        return;
    }
    let label = if state.timeline_unread > 0 {
        format!("[{} 条新记录 · End 最新]", state.timeline_unread)
    } else {
        "[End 最新]".to_owned()
    };
    let label = if label.width() <= usize::from(area.width - 2) {
        label
    } else {
        "[最新]".to_owned()
    };
    let width = label.width() as u16;
    let row = if state.regions.timeline.height >= 6 {
        area.bottom() - 3
    } else {
        area.bottom() - 1
    };
    state.timeline_latest_region = Rect::new(area.right() - 1 - width, row, width, 1);
    frame.render_widget(
        Paragraph::new(label).style(Style::default().fg(theme::ACCENT)),
        state.timeline_latest_region,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScrollbarMetrics {
    content_lines: usize,
    viewport_lines: usize,
    position: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScrollbarGeometry {
    track: Rect,
    thumb_start: u16,
    thumb_len: u16,
    max_offset: usize,
}

impl ScrollbarGeometry {
    fn new(area: Rect, viewport: ScrollViewport) -> Option<Self> {
        let metrics = viewport.scrollbar_metrics()?;
        if area.width < 2 || area.height <= 2 {
            return None;
        }
        let track = Rect::new(area.right() - 1, area.y + 1, 1, area.height - 2);
        let height = u128::from(track.height);
        let thumb_len = (height * metrics.viewport_lines as u128 / metrics.content_lines as u128)
            .max(1)
            .min(u128::from(track.height.saturating_sub(1).max(1))) as u16;
        let travel = track.height - thumb_len;
        let max_offset = metrics.content_lines - metrics.viewport_lines;
        let thumb_start = ((metrics.position as u128 * u128::from(travel) + max_offset as u128 / 2)
            / max_offset as u128) as u16;
        Some(Self {
            track,
            thumb_start,
            thumb_len,
            max_offset,
        })
    }

    fn same_track(self, other: Self) -> bool {
        self.track == other.track
            && self.thumb_len == other.thumb_len
            && self.max_offset == other.max_offset
    }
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

fn composer_feedback_text(state: &TuiState) -> Option<String> {
    state
        .input_feedback
        .as_ref()
        .map(ComposerFeedback::text)
        .or_else(|| {
            (!state.running)
                .then(|| state.submission_blocked.clone())
                .flatten()
        })
}

fn composer_feedback_lines(state: &TuiState, width: u16) -> Vec<String> {
    composer_feedback_text(state)
        .map(|text| wrap_conversation(&text, width))
        .unwrap_or_default()
}

fn draw_input(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::COMPOSER)),
        Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        ),
    );
    let width = area.width.saturating_sub(6);
    let mut feedback_lines = composer_feedback_lines(state, width);
    let feedback_height = feedback_lines
        .len()
        .min(4)
        .min(area.height.saturating_sub(3) as usize) as u16;
    let feedback_area = Rect::new(
        area.x + 4,
        area.bottom().saturating_sub(feedback_height + 1),
        width,
        feedback_height,
    );
    if feedback_lines.len() > usize::from(feedback_height) && feedback_height > 0 {
        feedback_lines.truncate(usize::from(feedback_height));
        *feedback_lines.last_mut().unwrap() = if width >= 14 {
            "… F3 查看完整提示".to_owned()
        } else {
            "… F3".to_owned()
        };
    }
    frame.render_widget(
        Paragraph::new(feedback_lines.join("\n")).style(Style::default().fg(theme::ERROR)),
        feedback_area,
    );
    let height = area.height.saturating_sub(2 + feedback_height).max(1) as usize;
    let rows = state.input.rows(width as usize);
    let (cursor_row, cursor_column) = state.input.position(&rows);
    state.input.viewport_row = state.input.viewport_row.min(cursor_row);
    if cursor_row >= state.input.viewport_row + height {
        state.input.viewport_row = cursor_row + 1 - height;
    }
    state.input.viewport_row = state
        .input
        .viewport_row
        .min(rows.len().saturating_sub(height));
    let empty = state.input.text.is_empty();
    let display = if state.running && !state.steering_enabled {
        "正在运行 · Esc 取消".to_owned()
    } else if empty && state.running {
        "补充当前任务 · Enter 发送 · F7 排队".to_owned()
    } else if empty {
        "描述问题，或输入 / 查看命令…".to_owned()
    } else {
        rows.iter()
            .skip(state.input.viewport_row)
            .take(height)
            .map(|row| &state.input.text[row.start..row.end])
            .collect::<Vec<_>>()
            .join("\n")
    };
    frame.render_widget(
        Paragraph::new("> ").style(Style::default().fg(if state.focus == Focus::Input {
            theme::ACCENT
        } else {
            theme::MUTED
        })),
        Rect::new(area.x + 2, area.y + 1, 2, 1),
    );
    frame.render_widget(
        Paragraph::new(display).style(Style::default().fg(
            if empty || (state.running && !state.steering_enabled) {
                theme::MUTED
            } else {
                theme::TEXT
            },
        )),
        Rect::new(area.x + 4, area.y + 1, width, height as u16),
    );
    if (!state.running || state.steering_enabled) && rows.len() > height && area.height >= 3 {
        let hint = format!(
            "{}–{} / {} 行",
            state.input.viewport_row + 1,
            (state.input.viewport_row + height).min(rows.len()),
            rows.len()
        );
        if hint.width() + 4 <= usize::from(area.width) {
            frame.render_widget(
                Paragraph::new(hint.clone())
                    .style(Style::default().fg(theme::MUTED).bg(theme::COMPOSER)),
                Rect::new(
                    area.right() - 2 - hint.width() as u16,
                    area.bottom() - 1,
                    hint.width() as u16,
                    1,
                ),
            );
        }
    }
    if (!state.running || state.steering_enabled)
        && state.management.is_none()
        && state.sessions.is_none()
        && state.models.is_none()
        && state.focus == Focus::Input
        && area.width >= 7
        && area.height >= 3
    {
        frame.set_cursor_position((
            area.x + 4 + (cursor_column as u16).min(width),
            area.y + 1 + (cursor_row - state.input.viewport_row) as u16,
        ));
    }
}

fn draw_help(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let mode = if !state.slash_suggestions().is_empty() {
        "方向键选择 · Enter 填入 · Esc 关闭"
    } else {
        match state.focus {
            Focus::Input => "Enter 提交 · Ctrl+J 换行 · F6 活动 · PgUp/PgDn 阅读",
            Focus::Timeline => "方向键选择 · Enter 详情 · End 最新",
            Focus::Detail => "方向键/翻页 阅读 · Enter 返回 · End 最新",
            Focus::Metadata => "方向键/翻页 阅读 · F3 收起",
            Focus::Activity => "↑↓ 选择 · ←→ 展开/收起 · F6 输入",
        }
    };
    let candidates = if state.running && state.steering_enabled {
        vec![
            "Enter 补充 · F7 排队 · Ctrl+J 换行 · Esc 取消".to_owned(),
            "Enter 补充 · F7 排队 · Esc 取消".to_owned(),
            "Enter 补充 · Esc 取消".to_owned(),
            "Esc 取消".to_owned(),
        ]
    } else if state.running {
        vec![
            "Esc 取消 · F2 观察 · Ctrl+C 退出".to_owned(),
            "Esc 取消 · Ctrl+C 退出".to_owned(),
            "Esc 取消".to_owned(),
            "Esc".to_owned(),
        ]
    } else if !state.slash_suggestions().is_empty() {
        vec![
            mode.to_owned(),
            "↑↓ 选择 · Enter 填入 · Esc 关闭".to_owned(),
            "Enter 填入 · Esc 关闭".to_owned(),
            "Enter".to_owned(),
        ]
    } else {
        let short = match state.focus {
            Focus::Input => "Enter 提交 · Ctrl+J 换行 · F2 观察",
            Focus::Timeline => "↑↓ 选择 · Enter 详情 · End 最新",
            Focus::Detail => "↑↓ 阅读 · Enter 返回 · End 最新",
            Focus::Metadata => "↑↓ 阅读 · F3 收起",
            Focus::Activity => "↑↓ 选择 · ←→ 展开/收起 · F6 输入",
        };
        let minimal = match state.focus {
            Focus::Input => "Enter 提交",
            Focus::Timeline => "Enter 详情",
            Focus::Detail => "Enter 返回",
            Focus::Metadata => "F3 收起",
            Focus::Activity => "F6 输入",
        };
        let key = if state.focus == Focus::Metadata {
            "F3"
        } else {
            "Enter"
        };
        let mut candidates = vec![format!("{mode} · F2 观察 · F4 模型 · Ctrl+Q 退出")];
        if state.focus == Focus::Input {
            candidates.push("Enter 提交 · F4 模型 · Ctrl+Q 退出".to_owned());
        }
        candidates.extend([short.to_owned(), minimal.to_owned(), key.to_owned()]);
        candidates
    };
    let text = candidates
        .into_iter()
        .find(|text| text.width() <= usize::from(area.width.saturating_sub(4)))
        .unwrap_or_default();
    let top = u16::from(area.height >= 3);
    let bottom = u16::from(area.height >= 2);
    frame.render_widget(
        Paragraph::new(text)
            .block(Block::default().padding(Padding::new(2, 2, top, bottom)))
            .style(Style::default().fg(theme::MUTED).bg(theme::BACKGROUND)),
        area,
    );
}

fn focused_border(focused: bool) -> Style {
    Style::default().fg(if focused { theme::ACCENT } else { theme::LINE })
}

fn trace_call_id(event: &TraceEvent) -> Option<u64> {
    match event {
        TraceEvent::CallIdAllocated { call_id, .. }
        | TraceEvent::CallRecorded { call_id }
        | TraceEvent::ToolQueued { call_id, .. }
        | TraceEvent::ToolAdmitted { call_id, .. }
        | TraceEvent::ToolStarted { call_id, .. }
        | TraceEvent::ToolFinished { call_id, .. }
        | TraceEvent::ToolSkipped { call_id }
        | TraceEvent::ToolAborted { call_id }
        | TraceEvent::ToolRejected { call_id }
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
        TraceEvent::ModelRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => {
            format!("model attempt {failed_attempt} failed · {kind:?}; retry in {delay_millis} ms")
        }
        TraceEvent::ModelRetryStarted { attempt } => {
            format!("model attempt {attempt} started")
        }
        TraceEvent::CompactionWaitThresholdReached { threshold_millis } => {
            format!("compaction still running · {threshold_millis} ms")
        }
        TraceEvent::CompactionRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => {
            format!(
                "compaction attempt {failed_attempt} failed · {kind:?}; retry in {delay_millis} ms"
            )
        }
        TraceEvent::CompactionRetryStarted { attempt } => {
            format!("compaction attempt {attempt} started")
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
        TraceEvent::ContextLimitReached {
            limit_bytes,
            actual_bytes,
        } => {
            format!("context limit · {actual_bytes}/{limit_bytes} bytes")
        }
        TraceEvent::ContextTokensMeasured {
            tokens,
            input_capacity_tokens,
            threshold_tokens,
            source,
        } => {
            format!(
                "context · {tokens}/{input_capacity_tokens} tokens · compact at {threshold_tokens} · {source:?}"
            )
        }
        TraceEvent::ContextTokenLimitReached {
            limit_tokens,
            actual_tokens,
        } => {
            format!("context limit · {actual_tokens}/{limit_tokens} tokens")
        }
        TraceEvent::CompactionStarted {
            history_entries,
            before_tokens,
            ..
        } => format!(
            "compaction started · history {history_entries} · {}",
            before_tokens.map_or_else(
                || "tokens unavailable".to_owned(),
                |value| format!("{value} tokens")
            )
        ),
        TraceEvent::CompactionSucceeded {
            history_entries_before,
            history_entries_after,
            before_tokens,
            after_tokens,
            checkpoint_sequence,
            ..
        } => format!(
            "compaction succeeded · history {history_entries_before}→{history_entries_after} · tokens {}→{} · checkpoint #{checkpoint_sequence}",
            before_tokens.map_or_else(|| "?".to_owned(), |value| value.to_string()),
            after_tokens.map_or_else(|| "?".to_owned(), |value| value.to_string())
        ),
        TraceEvent::CompactionFailed { reason, .. } => {
            format!("compaction failed · {reason:?}")
        }
        TraceEvent::CallIdAllocated { call_id, .. } => {
            format!("call {} allocated", call_id.value())
        }
        TraceEvent::CallRecorded { call_id } => format!("call {} recorded", call_id.value()),
        TraceEvent::ToolQueued {
            call_id,
            batch_position,
            concurrency,
            parallel_limit,
            execution_capacity,
        } => {
            format!(
                "call {} queued at {} · {concurrency:?} · batch limit {parallel_limit}, execution capacity {execution_capacity}",
                call_id.value(),
                batch_position
            )
        }
        TraceEvent::ToolAdmitted {
            call_id,
            batch_in_flight,
        } => {
            format!(
                "call {} admitted · {batch_in_flight} batch calls in flight",
                call_id.value()
            )
        }
        TraceEvent::ToolStarted { call_id, tool_name } => {
            format!("{} · call {} started", tool_name, call_id.value())
        }
        TraceEvent::ToolFinished { call_id, outcome } => {
            format!("call {} finished · {outcome:?}", call_id.value())
        }
        TraceEvent::ToolSkipped { call_id } => {
            format!("call {} skipped · turn cancelled", call_id.value())
        }
        TraceEvent::ToolAborted { call_id } => {
            format!("call {} aborted · result unconfirmed", call_id.value())
        }
        TraceEvent::ToolRejected { call_id } => {
            format!("call {} rejected · execution unavailable", call_id.value())
        }
        TraceEvent::OutputRecorded { call_id } => {
            format!("call {} output recorded", call_id.value())
        }
        TraceEvent::HistoryRejected { operation, error } => {
            format!("history rejected · {operation:?}/{error:?}")
        }
        TraceEvent::TurnCompleted => "turn completed".to_owned(),
        TraceEvent::TurnCancelled => "turn cancelled".to_owned(),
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

#[cfg(test)]
fn user_error(error: &TurnError) -> String {
    user_error_with_context(error, crate::access_diagnostics::AccessContext::Generic)
}

fn user_error_with_context(
    error: &TurnError,
    context: crate::access_diagnostics::AccessContext,
) -> String {
    match error {
        TurnError::Cancelled => "turn cancelled".to_owned(),
        TurnError::Model { kind, facts, .. } => crate::access_diagnostics::format_failure(
            *kind,
            *facts,
            context,
            crate::access_diagnostics::Operation::Generation,
        ),
        TurnError::History(_) => "internal history consistency failure".to_owned(),
        TurnError::ContextLimitExceeded {
            limit_bytes,
            actual_bytes,
        } => format!("context limit exceeded: {actual_bytes} bytes exceeds {limit_bytes}"),
        TurnError::ContextTokenLimitExceeded {
            limit_tokens,
            actual_tokens,
        } => {
            format!("context limit exceeded: {actual_tokens} tokens exceeds {limit_tokens}")
        }
        TurnError::CompactionFailed { .. } => "automatic context compaction failed".to_owned(),
        TurnError::IneffectiveCompaction { .. } => {
            "automatic context compaction did not reduce the request".to_owned()
        }
        TurnError::ContextLimitExceededAfterCompaction { .. } => {
            "context limit still exceeded after automatic compaction".to_owned()
        }
        TurnError::ContextTokenLimitExceededAfterCompaction { .. } => {
            "token context limit still exceeded after automatic compaction".to_owned()
        }
        TurnError::ThreadStore(_) => "thread persistence failure".to_owned(),
        TurnError::SessionUnavailableAfterPersistenceFailure => {
            "session unavailable after thread persistence failure".to_owned()
        }
    }
}

#[cfg(test)]
mod access_feedback_regression {
    #[test]
    fn live_turn_uses_explicit_provider_context_and_keeps_http_evidence() {
        let mut metadata = super::tests::metadata();
        metadata.access_context = crate::access_diagnostics::AccessContext::Deepseek;
        let mut state = super::TuiState::new(metadata);
        let error = codebase_agent::ModelError::new(
            codebase_agent::ModelErrorKind::RequestRejected,
            "private-key",
        )
        .with_facts(codebase_agent::ModelFailureFacts::HttpStatus(402));
        state.finish_turn(Err(error.into()));
        let rendered = state
            .conversation
            .messages
            .iter()
            .map(|message| message.source.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(rendered.contains("HTTP 402"));
        assert!(rendered.contains("余额"));
        assert!(!rendered.contains("private-key"));
    }
    #[test]
    fn model_failure_is_actionable_and_never_echoes_raw_diagnostic() {
        let error = codebase_agent::ModelError::new(
            codebase_agent::ModelErrorKind::Authentication,
            "secret-key-and-private-prompt",
        );
        let rendered = super::user_error(&error.into());
        assert!(rendered.contains("认证"), "{rendered}");
        assert!(rendered.contains("/configure"), "{rendered}");
        assert!(!rendered.contains("secret-key"));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use codebase_agent::{
        ContextTokenSource, ConversationCatalog, RestoredContextState, RestoredConversationEntry,
        RestoredSessionView, TurnCancellation,
    };
    use crossterm::event::{
        Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use futures::StreamExt;
    use futures::channel::mpsc::unbounded;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::layout::Rect;

    use super::{
        ContextGaugePhase, EventReader, Focus, ManagedTuiContext, ScrollViewport, SessionListItem,
        TimelineItem, ToolDetail, TuiMetadata, TuiRegions, TuiState, UiAction, draw, draw_body,
        format_session_activity, refresh_sessions, rename_session, wrap_conversation,
    };

    fn state() -> TuiState {
        TuiState::new(metadata())
    }

    fn modal_view() -> crate::model_management::View {
        let path = std::env::temp_dir().join(crate::new_runtime_id("modal-render"));
        std::fs::write(&path, include_str!("../config.example.json")).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load().unwrap();
        let view = crate::model_management::ModelManagement::new(store, snapshot).view();
        std::fs::remove_file(path).unwrap();
        view
    }

    #[test]
    fn model_modal_routes_paste_hover_wheel_and_click_without_touching_background() {
        let mut state = state();
        state.input = "background draft".to_owned().into();
        let mut view = modal_view();
        for row in &mut view.rows {
            row.unavailable = None;
            row.reasoning_available = false;
        }
        let mut target = view
            .rows
            .iter()
            .find(|row| row.id == "strata-coder")
            .unwrap_or(&view.rows[0])
            .clone();
        target.label = "OnlyClickableModel".to_owned();
        view.rows = vec![target.clone()];
        state.management = Some(super::model_management::ManagementState::selection(view));
        state.handle_event(Event::Paste(target.label.clone()));
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let buffer = terminal.backend().buffer();
        let (x, y) = (0..30)
            .find_map(|y| {
                let line = (0..100)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>();
                if !line.contains(&target.label)
                    || !(0..100).any(|x| buffer[(x, y)].bg == super::theme::SELECTED)
                {
                    return None;
                }
                (0..100)
                    .find(|&x| {
                        buffer[(x, y)].symbol() == "✓"
                            || buffer[(x, y)].symbol()
                                == target.label.chars().next().unwrap().to_string()
                    })
                    .map(|x| (x, y))
            })
            .expect("filtered model row remains visible");
        let event = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            })
        };
        assert!(matches!(
            state.handle_event(event(MouseEventKind::Moved)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_event(event(MouseEventKind::ScrollDown)),
            UiAction::Continue
        ));
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let UiAction::SelectModel(choice) =
            state.handle_event(event(MouseEventKind::Down(MouseButton::Left)))
        else {
            panic!("click must propagate model choice")
        };
        assert_eq!(choice.profile, target.id);
        assert_eq!(state.input.text, "background draft");
        assert!(!state.running);
    }

    #[test]
    fn management_modal_retains_dimmed_conversation_and_draft_at_supported_sizes() {
        for (width, height) in [(120, 40), (40, 20), (22, 5)] {
            for configure in [false, true] {
                let mut state = state();
                state.input = "UNSENT DRAFT".to_owned().into();
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let background = terminal.backend().buffer().clone();
                state.management = Some(if configure {
                    super::model_management::ManagementState::configuration(modal_view())
                } else {
                    super::model_management::ManagementState::selection(modal_view())
                });
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let buffer = terminal.backend().buffer();
                let mut text = String::new();
                for y in 0..height {
                    let mut x = 0;
                    while x < width {
                        let symbol = buffer[(x, y)].symbol();
                        text.push_str(symbol);
                        x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                    }
                }
                assert!(
                    text.contains(if configure {
                        "配置模型服务"
                    } else {
                        "选择工作模型"
                    }),
                    "{width}x{height}: {text}"
                );
                assert_eq!(state.input.text, "UNSENT DRAFT");
                if width == 120 {
                    let mut visible_background = 0;
                    for y in 0..height {
                        for x in 0..width {
                            if x < 20 || x >= 100 {
                                assert_eq!(buffer[(x, y)].symbol(), background[(x, y)].symbol());
                                if buffer[(x, y)].symbol() != " " {
                                    assert_eq!(buffer[(x, y)].fg, super::theme::LINE);
                                    visible_background += 1;
                                }
                            }
                        }
                    }
                    assert!(
                        visible_background > 0,
                        "dialog must retain the surrounding conversation shell"
                    );
                }
            }
        }
    }

    #[test]
    fn narrow_contact_modal_keeps_save_feedback_visible_below_hints() {
        let mut state = state();
        state.management = Some(super::model_management::ManagementState::configuration(
            modal_view(),
        ));
        let management = state.management.as_mut().unwrap();
        management.paste("OpenAI");
        management.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        management.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let mut terminal = Terminal::new(TestBackend::new(40, 20)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>()
            .replace(' ', "");
        assert!(
            text.contains("请输入APIkey"),
            "save feedback must remain visible: {text}"
        );
        assert!(text.contains("Enter提交"));
    }

    #[test]
    fn provider_modal_routes_custom_mouse_buttons_to_management_commands() {
        let mut state = state();
        state.input = "background draft".to_owned().into();
        state.management = Some(super::model_management::ManagementState::configuration(
            modal_view(),
        ));
        state.handle_event(Event::Paste("custom".to_owned()));
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        for (value, tabs) in [
            ("Provider", 1),
            ("https://example.invalid/v1/", 2),
            ("model", 4),
        ] {
            state.handle_event(Event::Paste(value.to_owned()));
            for _ in 0..tabs {
                state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let find = |symbol: &str| {
            let buffer = terminal.backend().buffer();
            (0..40)
                .find_map(|y| {
                    (2..120)
                        .find(|&x| {
                            buffer[(x, y)].symbol() == symbol && buffer[(x - 2, y)].symbol() == "["
                        })
                        .map(|x| (x, y))
                })
                .unwrap()
        };
        let (test_x, test_y) = find("测");
        let (save_x, save_y) = find("保");
        let click = |x, y| {
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            })
        };
        assert!(matches!(
            state.handle_event(click(test_x, test_y)),
            UiAction::Management(crate::model_management::Command::ProbeProvider { .. })
        ));
        assert!(matches!(
            state.handle_event(click(save_x, save_y)),
            UiAction::Management(crate::model_management::Command::SaveProvider(_))
        ));
        assert_eq!(state.input.text, "background draft");
        let management = state.management.as_mut().unwrap();
        management.receive(
            modal_view(),
            Ok(crate::model_management::Effect::ProviderSaved),
        );
        assert!(management.take_close());
    }

    #[test]
    #[ignore = "exports real modal TestBackend buffers for presentation review"]
    fn export_modal_text_renderings() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/modal-review");
        std::fs::create_dir_all(&directory).unwrap();
        for (width, height) in [(120, 40), (40, 20), (22, 5)] {
            for page in [
                "models",
                "thinking",
                "providers",
                "api-key",
                "custom",
                "files",
            ] {
                let mut state = state();
                state.input = "UNSENT DRAFT".to_owned().into();
                let mut view = modal_view();
                for row in &mut view.rows {
                    row.unavailable = None;
                    row.reasoning_available = true;
                }
                state.management = Some(if matches!(page, "models" | "thinking") {
                    super::model_management::ManagementState::selection(view)
                } else {
                    super::model_management::ManagementState::configuration(view)
                });
                let management = state.management.as_mut().unwrap();
                match page {
                    "thinking" | "api-key" => {
                        management.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    }
                    "custom" => {
                        management.paste("custom");
                        management.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    }
                    "files" => {
                        management
                            .handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
                    }
                    _ => {}
                }
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let buffer = terminal.backend().buffer();
                let text = (0..height)
                    .map(|y| {
                        let mut row = String::new();
                        let mut x = 0;
                        while x < width {
                            let symbol = buffer[(x, y)].symbol();
                            row.push_str(symbol);
                            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                        }
                        row
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                std::fs::write(directory.join(format!("{page}-{width}x{height}.txt")), text)
                    .unwrap();
            }
        }
    }

    #[test]
    fn rejected_blank_question_restores_only_the_editor_draft_and_management_preserves_it() {
        let mut state = state();
        let prior_messages = state.conversation.messages.len();
        state.input = "尚未发送的中文问题".to_owned().into();
        let question = match state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)) {
            UiAction::Submit(question) => question,
            _ => panic!("ordinary question should submit"),
        };
        let mut preferences = super::TuiPreferences {
            model_switch_view: Some(Box::new(state)),
            ..Default::default()
        };
        preferences.restore_draft(question);
        let mut state = TuiState::with_preferences(metadata(), &mut preferences);
        assert_eq!(state.input.text, "尚未发送的中文问题");
        assert_eq!(state.conversation.messages.len(), prior_messages);
        state.managed_commands = true;
        state.management_available = true;
        assert!(matches!(state.open_models(), UiAction::OpenManagement));
        assert_eq!(state.input.text, "尚未发送的中文问题");
        state.running = true;
        assert!(matches!(state.open_models(), UiAction::Continue));
        assert!(
            state
                .model_access_notice
                .unwrap()
                .label(100)
                .contains("运行中")
        );
    }

    #[test]
    fn editor_inserts_deletes_unicode_at_scalar_boundaries() {
        let mut editor = super::InputEditor::from("a中文🚀z".to_owned());
        editor.edit_key(KeyCode::Left, 10);
        editor.edit_key(KeyCode::Backspace, 10);
        assert_eq!(editor.text, "a中文z");
        editor.insert("\r\n\r\t\u{1b}\0x");
        assert_eq!(editor.text, "a中文\n\n    xz");
        editor.edit_key(KeyCode::Delete, 10);
        assert_eq!(editor.text, "a中文\n\n    x");
        editor.edit_key(KeyCode::Home, 10);
        assert_eq!(editor.cursor_byte, "a中文\n\n".len());
        editor.edit_key(KeyCode::Backspace, 10);
        assert_eq!(editor.text, "a中文\n    x");
        editor.edit_key(KeyCode::End, 10);
        assert_eq!(editor.cursor_byte, editor.text.len());
    }

    #[test]
    fn editor_vertical_navigation_and_exact_wrap_share_display_rows() {
        let mut editor = super::InputEditor::from("ab中文\nx\nab中文".to_owned());
        editor.edit_key(KeyCode::Up, 12);
        assert_eq!(editor.cursor_byte, "ab中文\nx".len());
        editor.edit_key(KeyCode::Up, 12);
        assert_eq!(editor.cursor_byte, "ab中文".len());
        editor.edit_key(KeyCode::Down, 12);
        editor.edit_key(KeyCode::Down, 12);
        assert_eq!(editor.cursor_byte, editor.text.len());
        let mut wrapped = super::InputEditor::from("ab中文".to_owned());
        let rows = wrapped.rows(6);
        assert_eq!(rows.len(), 2);
        assert_eq!(wrapped.position(&rows), (1, 0));
        wrapped.edit_key(KeyCode::Left, 6);
        assert_eq!(wrapped.position(&wrapped.rows(6)), (0, 4));
        wrapped.edit_key(KeyCode::Right, 6);
        assert_eq!(wrapped.position(&wrapped.rows(6)), (1, 0));
        assert!(wrapped.text.is_char_boundary(wrapped.cursor_byte));
    }

    #[test]
    fn multiline_paste_is_atomic_and_never_executes_local_commands() {
        let mut state = state();
        state.managed_commands = true;
        assert!(matches!(
            state.handle_event(Event::Paste("/new\r\n\r\n中文\t尾".to_owned())),
            UiAction::Continue
        ));
        assert!(state.slash_suggestions().is_empty());
        assert_eq!(state.input.text, "/new\n\n中文    尾");
        assert!(
            matches!(state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::Submit(text) if text == "/new\n\n中文    尾")
        );
        state.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        state.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(state.input.text, "a\n\n");
        state.begin_turn("running".to_owned());
        state.handle_event(Event::Paste("forbidden".to_owned()));
        state.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL));
        assert_eq!(state.input.text, "a\n\n");
        state.running = false;
        state.open_sessions(Vec::new());
        state.handle_event(Event::Paste("forbidden".to_owned()));
        assert_eq!(state.input.text, "a\n\n");
    }

    #[test]
    fn multiline_input_keeps_cursor_visible_and_preserves_history_anchor() {
        let mut state = state();
        state.conversation = (0..100).map(|i| format!("line {i}")).collect();
        render_at(&mut state, 80, 30);
        state.handle_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
        render_at(&mut state, 80, 30);
        let anchor = state.conversation_layout.anchor;
        state.handle_event(Event::Paste(
            "中文行\n\n第三行\n第四行\n第五行\n第六行\n最后行".to_owned(),
        ));
        for (width, height) in [(80, 30), (20, 18), (12, 9), (80, 30)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            assert!(state.input_region.height <= 7);
            assert_eq!(
                state.input_region.bottom(),
                height - super::help_height(height)
            );
            let (column, row) = terminal.get_cursor_position().map(|p| (p.x, p.y)).unwrap();
            assert!(column < width && row < height - 1);
            let rows = state.input.rows(width.saturating_sub(6) as usize);
            let (cursor_row, _) = state.input.position(&rows);
            assert!(cursor_row >= state.input.viewport_row);
            assert!(
                cursor_row
                    < state.input.viewport_row
                        + state.input_region.height.saturating_sub(2) as usize
            );
            assert_eq!(state.conversation_layout.anchor, anchor);
        }
        state.handle_key(KeyEvent::new(KeyCode::Home, KeyModifiers::CONTROL));
        assert_eq!(state.conversation_scroll.offset(), 0);
        assert_eq!(state.input.cursor_byte, state.input.text.len());
    }

    #[test]
    fn observation_panels_and_empty_left_footer_keep_their_spacing() {
        let mut state = state();
        let mut terminal = Terminal::new(TestBackend::new(150, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let panel = state.observation_area;
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(panel.x + 2, panel.y)].symbol(), "观");
        assert_eq!(state.metadata_toggle.y, panel.y + 1);
        assert_eq!(state.regions.timeline.bottom(), panel.bottom());
        for x in panel.x + 1..panel.right() {
            assert_eq!(buffer[(x, panel.bottom() - 1)].symbol(), " ");
            assert_eq!(buffer[(x, panel.bottom() - 1)].bg, super::theme::PANEL);
        }
        assert_eq!(buffer[(panel.x + 2, panel.bottom() - 3)].symbol(), "─");
        assert_eq!(buffer[(panel.x + 2, panel.bottom() - 2)].symbol(), "时");
        assert_eq!(buffer[(2, state.input_region.y - 1)].symbol(), " ");
        assert_eq!(
            buffer[(2, state.input_region.y - 1)].bg,
            super::theme::BACKGROUND
        );
        assert_eq!(buffer[(2, state.input_region.y)].symbol(), " ");
        assert_eq!(buffer[(2, state.input_region.y)].bg, super::theme::COMPOSER);
        assert_eq!(buffer[(2, state.input_region.y + 1)].symbol(), ">");
    }

    fn rendered_activity(state: &mut TuiState, width: u16) -> String {
        use unicode_width::UnicodeWidthStr;
        if let Some(id) = state.active_group {
            state.conversation.group_mut(id);
        }
        let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
        let mut text = String::new();
        for y in 0..24 {
            let mut x = 0;
            while x < width {
                let symbol = terminal.backend().buffer()[(x, y)].symbol();
                text.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            text.push('\n');
        }
        text
    }
    fn rendered_status(state: &mut TuiState, width: u16) -> String {
        use unicode_width::UnicodeWidthStr;
        let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
        let mut text = String::new();
        for y in [0, state.input_region.y - 1] {
            let mut x = 0;
            while x < width {
                let symbol = terminal.backend().buffer()[(x, y)].symbol();
                text.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn overflowing_input_reports_visible_rows_without_changing_draft() {
        let mut state = state();
        let draft = "第一行\n第二行\n第三行\n第四行\n第五行\n第六行\n第七行";
        state.handle_event(Event::Paste(draft.to_owned()));
        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        assert_eq!(state.input.text, draft);
        let row = state.input_region.bottom() - 1;
        let cells = terminal.backend().buffer();
        assert!((0..80).any(|x| cells[(x, row)].symbol() == "7"));
        assert!(state.input.viewport_row > 0);
        assert_eq!(
            terminal.get_cursor_position().unwrap().y,
            state.input_region.bottom() - 2
        );
    }
    #[test]
    fn header_is_one_row_with_centered_capacity_and_right_model_reasoning() {
        use unicode_width::UnicodeWidthStr;
        for (width, height) in [(100, 30), (40, 15), (24, 9), (12, 9)] {
            let mut state = state();
            state.model_identity = "opaque / vendor / protocol [SDK]".to_owned();
            state.model_presentation = Some(crate::app_config::ModelPresentation {
                name: "deepseek-flash".to_owned(),
                reasoning: codebase_agent::ReasoningPolicy::Enabled {
                    effort: Some("high".to_owned()),
                },
            });

            state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
                tokens: 18400,
                input_capacity_tokens: 936000,
                threshold_tokens: 800000,
                source: ContextTokenSource::Hybrid,
            });
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let row = |y: u16| {
                let mut text = String::new();
                let mut x = 0;
                while x < width {
                    let symbol = terminal.backend().buffer()[(x, y)].symbol();
                    text.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                text
            };
            assert!(row(0).contains('%'));
            if width == 100 {
                let header = row(0);
                assert!(header.contains("CodebaseAgent") && header.contains("Context"));
                let start = header.find("Context").unwrap();
                let end = header.find("2.0%").unwrap() + 4;
                assert!((start + end).abs_diff(usize::from(width)) <= 2);
                assert!(!row(1).contains("CodebaseAgent") && !row(1).contains("Context"));
            }
            let status = row(state.input_region.y - 1);
            assert!(
                !status.contains("Context")
                    && !status.contains("vendor")
                    && !status.contains("SDK")
            );
            if width == 100 {
                assert!(status.contains("deepseek-flash") && status.contains("思考high"));
                assert!(status.find("deepseek-flash").unwrap() > 50);
            }
            if state.observation_toggle.width > 0 {
                assert_eq!(state.observation_toggle.y, 0);
                if state.observation_auto.width > 0 {
                    assert!(state.observation_toggle.right() < state.observation_auto.x);
                    assert!(state.observation_auto.right() <= width);
                }
            }
        }
    }

    #[test]
    fn request_retry_compaction_and_cancel_keep_authoritative_phase() {
        use codebase_agent::{ModelErrorKind, TraceEvent};
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.observation_mode = super::ObservationMode::Hidden;
        for (event, expected) in [
            (TraceEvent::ModelRequested { history_len: 1 }, "正在思考中"),
            (
                TraceEvent::ModelWaitThresholdReached {
                    threshold_millis: 100,
                },
                "正在思考中",
            ),
            (
                TraceEvent::ModelRetryScheduled {
                    failed_attempt: 1,
                    kind: ModelErrorKind::RateLimited,
                    delay_millis: 1000,
                },
                "等待重试",
            ),
            (
                TraceEvent::ModelWaitThresholdReached {
                    threshold_millis: 100,
                },
                "等待重试",
            ),
            (TraceEvent::ModelRetryStarted { attempt: 2 }, "正在思考中"),
            (
                TraceEvent::CompactionStarted {
                    history_entries: 2,
                    before_tokens: Some(90),
                    before_bytes: 100,
                },
                "正在整理上下文",
            ),
            (
                TraceEvent::CompactionRetryScheduled {
                    failed_attempt: 1,
                    kind: ModelErrorKind::RateLimited,
                    delay_millis: 1000,
                },
                "整理上下文：等待重试",
            ),
            (
                TraceEvent::CompactionWaitThresholdReached {
                    threshold_millis: 100,
                },
                "整理上下文：等待重试",
            ),
            (
                TraceEvent::CompactionRetryStarted { attempt: 2 },
                "正在整理上下文",
            ),
            (
                TraceEvent::CompactionSucceeded {
                    history_entries_before: 2,
                    history_entries_after: 1,
                    before_tokens: Some(90),
                    after_tokens: Some(40),
                    before_bytes: 100,
                    after_bytes: 50,
                    checkpoint_sequence: 5,
                },
                "压缩完成",
            ),
            (TraceEvent::ModelRequested { history_len: 1 }, "正在思考中"),
            (
                TraceEvent::CompactionFailed {
                    reason: codebase_agent::CompactionFailureReason::RequestFailed,
                    before_tokens: Some(90),
                    after_tokens: None,
                    before_bytes: 100,
                    after_bytes: None,
                },
                "压缩失败",
            ),
        ] {
            state.activity.observe(&event);
            for width in [40, 150] {
                assert!(
                    rendered_activity(&mut state, width).contains(expected),
                    "phase: {expected}"
                );
            }
        }
        let cancellation = TurnCancellation::new();
        state.observe_cancellation(&cancellation);
        assert!(!state.activity.cancellation_requested);
        cancellation.cancel();
        state.observe_cancellation(&cancellation);
        state
            .activity
            .observe(&TraceEvent::ModelRequested { history_len: 2 });
        state.observe_context(&TraceEvent::ContextTokensMeasured {
            tokens: 90,
            input_capacity_tokens: 100,
            threshold_tokens: 80,
            source: ContextTokenSource::Estimated,
        });
        state.context_gauge.as_mut().unwrap().phase = ContextGaugePhase::CompactionFailed;
        assert!(rendered_activity(&mut state, 40).contains("取消中"));
        assert!(rendered_activity(&mut state, 40).contains("压缩失败"));
        // Cancellation request cannot override a real failure during persistence.
        state.activity.observe(&TraceEvent::TurnFailed {
            kind: codebase_agent::TurnFailureKind::History,
        });
        assert!(rendered_activity(&mut state, 40).contains("本轮失败"));
        state.observe_cancellation(&cancellation);
        state
            .activity
            .observe(&TraceEvent::ModelWaitThresholdReached {
                threshold_millis: 100,
            });
        assert_eq!(state.activity.label(), "本轮失败");
        state.begin_turn("next".to_owned());
        state.observe_cancellation(&TurnCancellation::new());
        assert!(!state.activity.cancellation_requested);
        assert_eq!(state.activity.label(), "运行中");
        assert!(matches!(
            TuiState::new(metadata()).activity.phase,
            super::RunPhase::Idle
        ));
    }

    #[tokio::test]
    async fn tool_count_uses_started_calls_and_tool_failure_is_not_turn_failure() {
        use codebase_agent::*;
        struct Model(bool);
        impl codebase_agent::Model for Model {
            async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
                if self.0 {
                    return Ok(ModelResponse::final_text("done"));
                }
                self.0 = true;
                Ok(ModelResponse::tool_calls([
                    ToolCallIntent::new(ProviderCallId::new("a"), "first", "{}"),
                    ToolCallIntent::new(ProviderCallId::new("b"), "second", "{}"),
                ])
                .unwrap())
            }
        }
        let mut agent = Agent::with_tool_executor(
            Model(false),
            ScriptedTool::from_results([ToolResult::failure("failed"), ToolResult::success("ok")]),
            AgentLimits::new(1, 1000000).unwrap(),
            SessionIdentity::new("t", "s").unwrap(),
        );
        agent.run_turn("question").await.unwrap();
        let starts = agent
            .trace_records()
            .iter()
            .filter_map(|record| match record.event() {
                TraceEvent::ToolStarted { call_id, .. } => Some(*call_id),
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut state = state();
        state.session_id = "s".to_owned();
        state.begin_turn("question".to_owned());
        for record in agent.trace_records() {
            state.observe(RunObservation::Trace(record.clone()));
            if matches!(
                record.event(),
                TraceEvent::ToolFinished {
                    outcome: ToolOutcome::Failure,
                    ..
                }
            ) {
                assert!(!state.activity.terminal());
                assert_eq!(state.activity.label(), "工具执行中 0");
            }
        }
        assert_eq!(state.activity.label(), "已完成");
        state.begin_turn("next".to_owned());
        state.activity.observe(&TraceEvent::ToolAdmitted {
            call_id: starts[0],
            batch_in_flight: 1,
        });
        assert!(state.activity.executing.is_empty());
        for call_id in [starts[0], starts[0], starts[1]] {
            state.activity.observe(&TraceEvent::ToolStarted {
                call_id,
                tool_name: "tool".to_owned(),
            });
        }
        assert!(rendered_activity(&mut state, 40).contains(state.activity.summary()));
        let cancellation = TurnCancellation::new();
        cancellation.cancel();
        state.observe_cancellation(&cancellation);
        state
            .activity
            .observe(&TraceEvent::ToolAborted { call_id: starts[0] });
        state
            .activity
            .observe(&TraceEvent::ToolRejected { call_id: starts[1] });
        assert!(state.activity.executing.is_empty());
        assert!(state.activity.label().starts_with("取消中"));
        state.activity.observe(&TraceEvent::ToolStarted {
            call_id: starts[0],
            tool_name: "late".to_owned(),
        });
        state.activity.observe(&TraceEvent::TurnCancelled);
        assert_eq!(state.activity.label(), "已取消");
        assert!(state.activity.executing.is_empty());
        state.activity.observe(&TraceEvent::ToolStarted {
            call_id: starts[1],
            tool_name: "late".to_owned(),
        });
        assert!(state.activity.executing.is_empty());
        state.finish_turn(Err(TurnError::Cancelled));
        assert_eq!(state.activity.summary(), "已取消");
    }

    #[tokio::test]
    async fn model_request_fact_is_visible_with_observation_hidden() {
        struct Model;
        impl codebase_agent::Model for Model {
            async fn sample(
                &mut self,
                _: codebase_agent::ModelRequest,
            ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
                Ok(codebase_agent::ModelResponse::final_text("answer"))
            }
        }
        let mut agent = codebase_agent::Agent::new(
            Model,
            codebase_agent::AgentLimits::new(1, 1_000_000).unwrap(),
            codebase_agent::SessionIdentity::new("thread", "session").unwrap(),
        );
        agent.run_turn("question").await.unwrap();
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.observation_mode = super::ObservationMode::Hidden;
        for record in agent.trace_records() {
            state.observe(codebase_agent::RunObservation::Trace(record.clone()));
            if matches!(
                record.event(),
                codebase_agent::TraceEvent::ModelRequested { .. }
            ) {
                let mut terminal = Terminal::new(TestBackend::new(60, 24)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let text = terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>();
                assert!(text.contains("思"));
                assert!(!text.contains("第"));
            }
        }
        let (sender, mut receiver) = unbounded();
        let mut batched = TuiState::new(metadata());
        batched.begin_turn("question".to_owned());
        for record in agent.trace_records() {
            sender
                .unbounded_send(codebase_agent::RunObservation::Trace(record.clone()))
                .unwrap();
        }
        assert_eq!(
            super::drain_ready_observations(&mut batched, &mut receiver, 0),
            0
        );
        assert_eq!(
            super::drain_ready_observations(&mut batched, &mut receiver, 2),
            2
        );
        assert_eq!(batched.timeline.len(), 2);
        assert_eq!(batched.activity.summary(), "正在思考中");
        // Yield point between bounded batches: input/cancellation remains actionable.
        let cancellation = TurnCancellation::new();
        cancellation.cancel();
        batched.observe_cancellation(&cancellation);
        assert_eq!(batched.activity.summary(), "取消中");
        super::drain_ready_observations(&mut batched, &mut receiver, 128);
        assert_eq!(
            batched
                .timeline
                .iter()
                .map(|item| item.label.clone())
                .collect::<Vec<_>>(),
            agent
                .trace_records()
                .iter()
                .map(|record| format!("实时 {}", super::format_trace(record)))
                .collect::<Vec<_>>()
        );
        assert_eq!(batched.activity.summary(), "已完成");
        assert_eq!(
            super::drain_ready_observations(&mut batched, &mut receiver, 128),
            0
        );
        drop(sender);
        assert_eq!(
            super::drain_ready_observations(&mut batched, &mut receiver, 128),
            0
        );
    }

    #[test]
    fn concise_status_keeps_counts_and_backoff_in_metadata_only() {
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.activity.phase = super::RunPhase::Tools;
        for count in [0, 2] {
            state.activity.executing = (0..count).collect();
            assert_eq!(
                state.activity.summary(),
                if count == 0 {
                    "正在处理结果"
                } else {
                    "工具执行中"
                }
            );
            assert!(super::metadata_text(&state).contains(&format!("工具执行中 {count}")));
            assert!(rendered_activity(&mut state, 40).contains(state.activity.summary()));
        }
        state
            .activity
            .observe(&codebase_agent::TraceEvent::ModelRetryScheduled {
                failed_attempt: 1,
                kind: codebase_agent::ModelErrorKind::RateLimited,
                delay_millis: 1000,
            });
        assert_eq!(state.activity.summary(), "等待重试");
        assert!(super::metadata_text(&state).contains("第2次 · 退避1000ms"));
        assert!(!rendered_activity(&mut state, 150).contains("1000ms"));
        state
            .activity
            .observe(&codebase_agent::TraceEvent::ModelRequested { history_len: 3 });
        assert_eq!(state.activity.summary(), "正在思考中");
    }

    #[test]
    fn visual_controls_match_mouse_geometry_and_metadata_is_scrollable() {
        let mut state = state();
        state.repository_root = format!("D:/{}", "long-folder/".repeat(50));
        render_at(&mut state, 150, 35);
        let toggle = state.metadata_toggle;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: toggle.x,
            row: toggle.y,
            modifiers: KeyModifiers::NONE,
        });
        render_at(&mut state, 150, 35);
        assert_eq!(state.focus, Focus::Metadata);
        assert!(state.metadata_expanded);
        state.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        assert!(state.metadata_scroll.offset() > 0);
        let toggle = state.observation_toggle;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: toggle.x,
            row: toggle.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.observation_mode, super::ObservationMode::Hidden);
        assert_eq!(state.focus, Focus::Input);
        render_at(&mut state, 8, 5);
        assert_eq!(state.observation_toggle, Rect::default());
    }

    #[test]
    fn markdown_answer_renders_semantics_without_changing_source() {
        let original =
            "Agent\n# 标题\n\n中文 **重点** 与 `code`。\n\n- 列表\n\n```rust\n  fn main() {}\n```"
                .to_owned();
        let messages = vec![original.clone()];
        let lines = super::conversation_lines(&messages, 50);
        let text = lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("重点") && text.contains("fn main()"));
        assert!(!text.contains("**重点**"));
        assert!(!text.contains("```"));
        assert_eq!(messages[0], original);
    }

    #[test]
    fn same_message_content_growth_invalidates_layout_without_appending_an_entry() {
        let mut state = state();
        state.conversation.push("Agent\nfirst".to_owned());
        render_at(&mut state, 80, 24);
        assert!(state.conversation.replace_body(
            0,
            "first\n\nNEW CONTENT 中文",
            super::DeliveryState::Delivered
        ));
        render_at(&mut state, 80, 24);
        assert_eq!(state.conversation.len(), 1);
        assert!(
            state
                .conversation_layout
                .lines
                .iter()
                .any(|line| line.text.contains("NEW CONTENT"))
        );
    }

    #[test]
    fn snapshot_updates_finalize_in_one_slot_and_match_one_shot_rendering() {
        let source = "# 中文标题\n\n**重点** [链接](https://example.test)\n\n```rust\n  fn main() {\n    run();\n  }\n```";
        let mut growing = state();
        let id = growing.conversation.push_message(
            super::MessagePresentation::Agent,
            "Agent",
            "",
            super::DeliveryState::Preview,
        );
        for end in source
            .char_indices()
            .map(|(byte, _)| byte)
            .chain([source.len()])
        {
            growing
                .conversation
                .replace_body(id, &source[..end], super::DeliveryState::Preview);
            render_at(&mut growing, 40, 24);
            assert_eq!(growing.conversation.len(), 1);
            assert!(
                growing
                    .conversation_layout
                    .lines
                    .iter()
                    .any(|line| line.text.contains("未交付"))
            );
            assert!(
                growing
                    .conversation_layout
                    .lines
                    .windows(2)
                    .all(|pair| pair[0].position <= pair[1].position)
            );
        }
        assert!(
            growing
                .conversation
                .replace_body(id, source, super::DeliveryState::Delivered)
        );
        let revision = growing.conversation.messages[0].revision;
        assert!(
            growing
                .conversation
                .replace_body(id, source, super::DeliveryState::Delivered)
        );
        assert_eq!(growing.conversation.messages[0].revision, revision);
        let mut once = state();
        once.conversation.push_message(
            super::MessagePresentation::Agent,
            "Agent",
            source,
            super::DeliveryState::Delivered,
        );
        for width in [40, 80, 150] {
            render_at(&mut growing, width, 30);
            render_at(&mut once, width, 30);
            assert_eq!(growing.conversation.len(), 1);
            let text = |state: &TuiState| {
                state
                    .conversation_layout
                    .lines
                    .iter()
                    .map(|line| (line.text.clone(), line.spans.clone(), line.position))
                    .collect::<Vec<_>>()
            };
            assert_eq!(text(&growing), text(&once));
        }
        assert_eq!(
            &growing.conversation.messages[0].source,
            &format!("Agent\n{source}")
        );
        growing.conversation.clear();
        let new = growing.conversation.push_message(
            super::MessagePresentation::Agent,
            "Agent",
            "new",
            super::DeliveryState::Preview,
        );
        assert_ne!(new, id);
        assert!(!growing.conversation.replace_body(
            id,
            "late old update",
            super::DeliveryState::Preview
        ));
    }

    #[test]
    fn markdown_reflow_and_active_updates_preserve_historical_reading_anchor() {
        let mut state = state();
        let original = format!("# 报告\n\n{}", (0..60).map(|number| format!("段落 {number} **中文重点** 与 `code` 和很长的原文内容，需要在窄窗口重新换行。\n\n")).collect::<String>());
        let old = state.conversation.push_message(
            super::MessagePresentation::Agent,
            "Agent",
            &original,
            super::DeliveryState::Delivered,
        );
        let active = state.conversation.push_message(
            super::MessagePresentation::Agent,
            "Agent",
            "```rust\n  partial",
            super::DeliveryState::Preview,
        );
        render_at(&mut state, 100, 24);
        state.conversation_scroll.jump_to_start();
        state.conversation_scroll.scroll_down(15);
        render_at(&mut state, 100, 24);
        let anchor = state.conversation_layout.anchor.unwrap();
        assert_eq!(anchor.entry, old);
        for (width, body) in [
            (40, "```rust\n  fn main()"),
            (150, "```rust\n  fn main() {}\n```"),
            (100, "# Finished\n\n**done**"),
        ] {
            state
                .conversation
                .replace_body(active, body, super::DeliveryState::Preview);
            render_at(&mut state, width, 24);
            assert_eq!(state.conversation_layout.anchor, Some(anchor));
            let line = &state.conversation_layout.lines[state.conversation_scroll.offset];
            assert_eq!(line.position.entry, old);
            assert!(line.position <= anchor);
            assert!(state.conversation[old].is_char_boundary(anchor.byte));
        }
        assert_eq!(state.conversation_unread, 3);
        assert_eq!(
            state.conversation.messages[0].source,
            format!("Agent\n{original}")
        );
        state.conversation_scroll.jump_to_end();
        render_at(&mut state, 40, 24);
        assert_eq!(state.conversation_unread, 0);
        assert!(state.conversation_scroll.follows_tail());
    }

    #[test]
    fn only_answer_bodies_use_markdown_including_restored_answers() {
        let mut metadata = metadata();
        metadata.restored_session = Some(RestoredSessionView {
            history_entries: 2,
            context: None,
            conversation: vec![
                RestoredConversationEntry::UserMessage("**literal question**".to_owned()),
                RestoredConversationEntry::AssistantMessage {
                    content: "# Recovered\n\n**answer**".to_owned(),
                    delivered: true,
                },
            ],
        });
        let mut state = TuiState::new(metadata);
        state
            .conversation
            .push("Error\n**literal error**".to_owned());
        render_at(&mut state, 100, 30);
        let text = state
            .conversation_layout
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("**literal question**") && text.contains("**literal error**"));
        assert!(text.contains("Recovered") && text.contains("answer"));
        assert!(!text.contains("# Recovered") && !text.contains("**answer**"));
        assert!(
            state
                .conversation
                .join("\n")
                .contains("# Recovered\n\n**answer**")
        );
    }

    #[test]
    fn display_preview_stops_on_cancel_without_becoming_a_delivered_answer() {
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.show_answer_preview("**partial**");
        let preview = state.active_answer.unwrap();
        state.finish_turn(Err(codebase_agent::TurnError::Cancelled));
        assert!(state.active_answer.is_none());
        let message = state
            .conversation
            .messages
            .iter()
            .find(|message| message.id == preview)
            .unwrap();
        assert_eq!(message.delivery, super::DeliveryState::Audit);
        let source = message.source.clone();
        state.show_answer_preview("late ignored");
        assert_eq!(state.conversation[preview], source);
        render_at(&mut state, 80, 24);
        assert!(
            state
                .conversation_layout
                .lines
                .iter()
                .any(|line| line.text.contains("未交付"))
        );
        assert!(
            !state
                .conversation_layout
                .lines
                .iter()
                .any(|line| line.text.contains("生成中"))
        );
    }

    #[tokio::test]
    async fn successful_turn_replaces_preview_with_authoritative_final_text_once() {
        struct Model;
        impl codebase_agent::Model for Model {
            async fn sample(
                &mut self,
                _: codebase_agent::ModelRequest,
            ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
                Ok(codebase_agent::ModelResponse::final_text(
                    "**canonical final**",
                ))
            }
        }
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.show_answer_preview("provisional");
        let preview = state.active_answer.unwrap();
        state.show_answer_preview("provisional changed");
        assert_eq!(
            state
                .conversation
                .messages
                .iter()
                .filter(|m| m.activity.is_none())
                .count(),
            2
        );
        let mut agent = codebase_agent::Agent::new(
            Model,
            codebase_agent::AgentLimits::new(1, 1_000_000).unwrap(),
            codebase_agent::SessionIdentity::new("thread", "session").unwrap(),
        );
        let result = agent.run_turn("question").await;
        state.finish_turn(result);
        assert_eq!(
            state
                .conversation
                .messages
                .iter()
                .filter(|m| m.activity.is_none())
                .count(),
            2
        );
        assert!(state.active_answer.is_none());
        assert_eq!(state.conversation[preview], "Agent\n**canonical final**");
        assert_eq!(
            state.conversation.messages[1].delivery,
            super::DeliveryState::Delivered
        );
        state.show_answer_preview("late ignored");
        assert_eq!(state.conversation[preview], "Agent\n**canonical final**");
        state.begin_turn("next".to_owned());
        state.show_answer_preview("new attempt preview");
        assert_ne!(state.active_answer, Some(preview));
        assert_eq!(state.conversation[preview], "Agent\n**canonical final**");
    }

    #[test]
    fn role_spacing_and_rails_keep_source_positions_and_column_budget() {
        use unicode_width::UnicodeWidthStr;
        let messages = vec![
            "You\n中文输入与 Unicode 🚀 文本".to_owned(),
            "Agent\n正文\n\n尾行".to_owned(),
        ];
        let lines = super::conversation_lines(&messages, 12);
        assert!(
            lines
                .windows(2)
                .all(|pair| pair[0].position <= pair[1].position)
        );
        for line in &lines {
            let visible = super::conversation_display_line(line)
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>();
            assert!(visible.width() <= 12);
            let source = &messages[line.position.entry];
            if line.position.byte <= source.len() {
                assert!(source.is_char_boundary(line.position.byte));
            }
        }
        assert_eq!(lines[1].text, "");
        assert_eq!(lines[2].position.byte, "You\n".len());
    }

    #[test]
    fn narrow_status_keeps_compaction_phase_before_capacity_numbers() {
        for width in [40, 60] {
            for (phase, expected) in [
                (ContextGaugePhase::Approaching, "接近阈值"),
                (ContextGaugePhase::AtThreshold, "达到阈值"),
                (ContextGaugePhase::Compacting, "压缩中"),
                (ContextGaugePhase::CompactionFailed, "压缩失败"),
            ] {
                let mut state = state();
                state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
                    tokens: 650000,
                    input_capacity_tokens: 936000,
                    threshold_tokens: 800000,
                    source: ContextTokenSource::Hybrid,
                });
                state.context_gauge.as_mut().unwrap().phase = phase;
                let status = rendered_status(&mut state, width);
                assert!(status.contains(expected), "{width}: {status}");
            }
        }
    }

    #[test]
    #[ignore = "exports actual TestBackend cells for visual review"]
    fn export_reference_renderings() {
        use ratatui::style::Color;
        let output = std::path::Path::new("tmp/interaction-reference/startup-header");
        std::fs::create_dir_all(output).unwrap();
        for (name, width, height) in [
            ("wide", 150, 40),
            ("ordinary", 100, 34),
            ("narrow", 85, 34),
            ("empty", 100, 30),
            ("startup-selected", 100, 30),
            ("header-short", 24, 9),
            ("running", 150, 36),
            ("failure", 100, 30),
            ("metadata", 150, 40),
            ("narrow-warning", 40, 30),
            ("multiline-wide", 150, 35),
            ("multiline-narrow", 40, 24),
            ("recovery-conversation", 100, 36),
            ("recovery-wide", 150, 45),
            ("recovery-narrow", 70, 32),
            ("markdown-wide", 150, 44),
            ("markdown-narrow", 60, 42),
            ("markdown-fallback", 100, 34),
            ("markdown-preview", 100, 30),
            ("shell-wide", 150, 40),
            ("shell-narrow", 60, 28),
            ("shell-short", 40, 12),
            ("shell-running", 100, 32),
            ("shell-empty", 100, 26),
            ("shell-multiline", 100, 30),
            ("shell-failure", 40, 28),
            ("polish-wide", 150, 48),
            ("polish-narrow", 40, 48),
            ("polish-stacked", 20, 44),
            ("polish-details", 150, 40),
            ("polish-input", 80, 30),
            ("polish-sessions", 100, 32),
            ("polish-sessions-empty", 60, 24),
            ("p10-syntax-wide", 100, 36),
            ("p10-syntax-narrow", 40, 36),
            ("p10-timeline-wide", 150, 36),
            ("p10-timeline-narrow", 30, 30),
            ("p10-timeline-detail", 150, 40),
            ("p10-commands-wide", 80, 24),
            ("p10-commands-narrow", 24, 24),
            ("p10-commands-short", 24, 12),
            ("models-wide", 100, 30),
            ("models-narrow", 24, 24),
            ("models-short", 24, 9),
            ("models-short-detail", 24, 9),
        ] {
            let mut state = state();
            state.model_presentation = Some(crate::app_config::ModelPresentation {
                name: "deepseek-flash".to_owned(),
                reasoning: codebase_agent::ReasoningPolicy::Enabled {
                    effort: Some("high".to_owned()),
                },
            });
            state.repository_root = "D:/Program/AgentLab/fixture-rust-sample".to_owned();

            state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
                tokens: 18400,
                input_capacity_tokens: 936000,
                threshold_tokens: 800000,
                source: ContextTokenSource::Hybrid,
            });
            if !matches!(name, "empty" | "startup-selected" | "header-short") {
                state.conversation = vec![
                    "You\n介绍一下这个程序，入口在哪里？".to_owned(),
                    "Agent\n这是一个小型 Rust 二进制示例工程。\n\n程序从 src/main.rs 的 main 函数开始执行。\n它读取配置，初始化运行环境，然后进入交互循环。\n\n目录结构\nCargo.toml  — 工程配置\nsrc/main.rs — 程序入口\n\n接下来可以继续查看入口调用的函数。".to_owned(),
                ].into();
                state.timeline = vec![
                    TimelineItem {
                        summary: None,
                        label: "#041 T2 S2 · call 5 allocated".to_owned(),
                        call_id: Some((state.session_id.clone(), 5)),
                    },
                    TimelineItem {
                        summary: None,
                        label: "#042 T2 S2 · list_files started".to_owned(),
                        call_id: Some((state.session_id.clone(), 5)),
                    },
                    TimelineItem {
                        summary: None,
                        label: "#043 T2 S2 · call 5 finished · Success".to_owned(),
                        call_id: Some((state.session_id.clone(), 5)),
                    },
                ];
                state.selected_timeline = Some(2);
                state.conversation.tools.insert(
                    (state.session_id.clone(), 5),
                    ToolDetail {
                        tool_name: "list_files".to_owned(),
                        arguments: Some("{\"path\":\"src\"}".to_owned()),
                        output: Some("src/main.rs\nsrc/lib.rs".to_owned()),
                        is_error: false,
                    },
                );
                state.detail_expanded = true;
            } else {
                state.thread_id = "new".to_owned();
                state.session_id = "not-started".to_owned();

                state.context_gauge = None;
                if name == "empty" {
                    state.model_presentation = None;
                }
            }
            if name == "narrow" {
                state.observation_mode = super::ObservationMode::Open;
            }
            if name == "metadata" {
                state.metadata_expanded = true;
            }
            if name == "running" {
                state.running = true;

                state
                    .activity
                    .observe(&codebase_agent::TraceEvent::ModelRequested { history_len: 2 });
            }
            if name == "failure" {
                state
                    .activity
                    .observe(&codebase_agent::TraceEvent::TurnFailed {
                        kind: codebase_agent::TurnFailureKind::Model,
                    });
                state
                    .conversation
                    .push("Error\nmodel failed: RequestTimeout".to_owned());
            }
            if name == "narrow-warning" {
                state
                    .activity
                    .observe(&codebase_agent::TraceEvent::TurnFailed {
                        kind: codebase_agent::TurnFailureKind::Compaction,
                    });
                state.context_gauge.as_mut().unwrap().phase = ContextGaugePhase::CompactionFailed;
            }
            if name.starts_with("multiline-") {
                state.handle_event(Event::Paste("请检查下面的调用路径，说明入口与错误处理：\n\n入口 main → 初始化配置 → 运行任务\n这里有中文、emoji 🚀 与长行软换行需要一起验证。\n\n最后，请给出修改建议。".to_owned()));
            }
            if name != "empty" && name != "running" && name != "failure" && name != "narrow-warning"
            {
                state
                    .activity
                    .observe(&codebase_agent::TraceEvent::TurnCompleted);
            }
            if name.starts_with("recovery-") {
                state = TuiState::new(recovered_tool_metadata());
                if name != "recovery-conversation" {
                    state.observation_mode = super::ObservationMode::Open;
                    let session = if name == "recovery-wide" {
                        "old-one"
                    } else {
                        "old-two"
                    };
                    let selected = state
                        .timeline
                        .iter()
                        .position(|item| item.call_id == Some((session.to_owned(), 1)))
                        .unwrap();
                    state.select_timeline(selected);
                    state.detail_expanded = true;
                }
            }
            if name.starts_with("markdown-") {
                state = TuiState::new(metadata());
                state.begin_turn("请用标题、列表和代码块说明程序入口。".to_owned());
                if name == "markdown-preview" {
                    state.show_answer_preview("## 正在分析\n\n已找到 **入口函数**，正在检查调用关系。\n\n```rust\n  fn main() {\n    // 尚未生成完整内容");
                } else {
                    let body = if name == "markdown-fallback" {
                        "# 原文降级\n\n下面的表格保留原始结构与文本：\n\n| 名称 | 状态 |\n| --- | --- |\n| 工具 | **完成** |\n\n<div>HTML 保留为文字</div>\n\n注释[^a]\n\n[^a]: 脚注定义仍可阅读。\n\n![示意](missing-image.png)"
                    } else {
                        "# 程序入口\n\n**入口函数**位于 `src/main.rs:1`，初始化完成后执行任务。\n\n> 本工具只读取目标仓库。\n\n## 调用顺序\n\n1. 读取配置\n2. 初始化运行环境\n   - 检查输入与错误\n3. 执行任务\n\n```rust\n  fn main() {\n      let config = load_config();\n      run(config);\n  }\n```\n\n更多说明见 [文档](https://example.test/docs)。\n\n---\n\n可以继续询问 **错误处理** 或调用路径。"
                    };
                    state.conversation.push_message(
                        super::MessagePresentation::Agent,
                        "Agent",
                        body,
                        super::DeliveryState::Delivered,
                    );
                    state.running = false;
                    state.activity.finish(super::RunPhase::Completed);
                }
            }
            if name.starts_with("shell-") {
                state = TuiState::new(metadata());
                state.repository_root = "sample-repository".to_owned();
                if name != "shell-empty" {
                    state
                        .conversation
                        .push("You\n请介绍这个代码库的入口。".to_owned());
                    state.conversation.push("Agent\n## 入口说明\n\n**入口**位于 `src/main.rs`。\n\n- 读取配置\n- 初始化环境\n- 执行任务\n\n可以继续查看错误处理和调用路径。".to_owned());
                }
                if name == "shell-running" {
                    state.begin_turn("继续查看调用关系".to_owned());
                }
                if name == "shell-multiline" {
                    state.handle_event(Event::Paste(
                        "请说明以下问题：\n\n入口调用路径\n失败时如何处理\n\n请用代码块举例。"
                            .to_owned(),
                    ));
                }
                if name == "shell-failure" {
                    state.activity.finish(super::RunPhase::Failed);
                    state
                        .conversation
                        .push("Error\n模型请求失败，请稍后重试。".to_owned());
                    state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
                        tokens: 850_000,
                        input_capacity_tokens: 936_000,
                        threshold_tokens: 800_000,
                        source: ContextTokenSource::Hybrid,
                    });
                    state.context_gauge.as_mut().unwrap().phase =
                        ContextGaugePhase::CompactionFailed;
                }
            }
            if name.starts_with("polish-") {
                if matches!(name, "polish-wide" | "polish-narrow" | "polish-stacked") {
                    state = TuiState::new(metadata());
                    state.observation_mode = super::ObservationMode::Hidden;
                    state
                        .conversation
                        .push("You\n介绍模块职责与调用入口。".to_owned());
                    state.conversation.push("Agent\n## 模块与职责\n\n| 模块 | 职责 | 状态 |\n| :--- | :--- | ---: |\n| `src/main.rs` | 应用入口与配置 | 已完成 |\n| `src/agent` | 执行任务与恢复会话 | 已完成 |\n| `src/tui.rs` | 终端展示与阅读 | 优化中 |\n\n### 入口示例\n\n```rust\n  fn main() {\n      let config = load_config();\n\n      run(config);\n  }\n```\n\n更多细节见 [文档](https://example.test/docs)。".to_owned());
                }
                if name == "polish-details" {
                    state
                        .conversation
                        .tools
                        .get_mut(&(state.session_id.clone(), 5))
                        .unwrap()
                        .is_error = true;
                    state
                        .conversation
                        .tools
                        .get_mut(&(state.session_id.clone(), 5))
                        .unwrap()
                        .output = Some("目标路径不存在。\n请核对仓库内相对路径。".to_owned());
                }
                if name == "polish-input" {
                    state = TuiState::new(metadata());
                    state.handle_event(Event::Paste(
                        "请分别解释：\n入口\n配置\n工具\n恢复\n错误\n取消\n并给出示例。".to_owned(),
                    ));
                }
                if name.starts_with("polish-sessions") {
                    state.open_sessions(if name == "polish-sessions-empty" {
                        vec![]
                    } else {
                        vec![
                            SessionListItem {
                                path: "fixture-current.jsonl".into(),
                                label: "2026-10-07 14:20 · 入口说明 · 8 条消息".to_owned(),
                                detail: String::new(),
                                search_text: String::new(),
                                available: true,
                                current: true,
                            },
                            SessionListItem {
                                path: "fixture-old.jsonl".into(),
                                label: "2026-10-06 11:30 · 模块职责 · 6 条消息".to_owned(),
                                detail: String::new(),
                                search_text: String::new(),
                                available: true,
                                current: false,
                            },
                            SessionListItem {
                                path: "fixture-invalid.jsonl".into(),
                                label: "历史记录读取失败".to_owned(),
                                detail: String::new(),
                                search_text: String::new(),
                                available: false,
                                current: false,
                            },
                        ]
                    });
                }
            }
            if name.starts_with("p10-") {
                state = TuiState::new(metadata());
                state.managed_commands = true;
                state.repository_root = "sample-repository".to_owned();
                if name.starts_with("p10-syntax") {
                    state.conversation.push_message(
                        super::MessagePresentation::Agent,
                        "Agent",
                        "## 代码示例\n\n```rust\nfn main() {\n    let message = \"你好，world\";\n    // 保留空行与缩进\n\n    println!(\"{}\", message);\n}\n```\n\n```python\ndef greet(name):\n    # 同一回答可以有多个语言\n    return f\"Hello, {name}\"\n```\n\n```unknown-language\n这里保持普通代码颜色\n```",
                        super::DeliveryState::Delivered,
                    );
                } else if name.starts_with("p10-timeline") {
                    state.observation_mode = super::ObservationMode::Open;
                    state.timeline = [
                        ("实时 · 工具开始 · #7 · 读取文件", Some(7)),
                        ("实时 · 工具错误 · #7", Some(7)),
                        ("实时 · 模型仍在处理 · 已达 2000 ms", None),
                        ("恢复 · 结果未知 · 调用 #8 · T2", None),
                        ("历史 · 结果已保存 · #3 · read_file · T1", Some(3)),
                        ("实时 · 问题处理已取消", None),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (summary, call))| TimelineItem {
                        summary: Some(summary.to_owned()),
                        label: format!("fixture #{index} · full event scope retained locally"),
                        call_id: call.map(|call| (state.session_id.clone(), call)),
                    })
                    .collect();
                    state.conversation.tools.insert(
                        (state.session_id.clone(), 7),
                        ToolDetail {
                            tool_name: "read_file".to_owned(),
                            arguments: Some("{\"path\":\"missing.rs\"}".to_owned()),
                            output: Some("FileNotFound".to_owned()),
                            is_error: true,
                        },
                    );
                    state.conversation.tools.insert(
                        (state.session_id.clone(), 3),
                        ToolDetail {
                            tool_name: "read_file".to_owned(),
                            ..ToolDetail::default()
                        },
                    );
                    state.selected_timeline = Some(1);
                    state.timeline_follow = false;
                    state.detail_expanded = name == "p10-timeline-detail";
                } else {
                    state.input = "/".to_owned().into();
                }
            }
            if name.starts_with("models-") {
                state = model_state();
                state.input = "draft\nsecond line".to_owned().into();
                state.open_models();
                if name == "models-short-detail" {
                    state.models.as_mut().unwrap().detail_scroll = 3;
                }
            }
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let rgb = |color, fallback| match color {
                Color::Rgb(r, g, b) => [r, g, b],
                _ => fallback,
            };
            let buffer = terminal.backend().buffer().content();
            let base = rgb(super::theme::BACKGROUND, [12, 12, 12]);
            let cells = buffer
                .iter()
                .enumerate()
                .map(|(index, cell)| {
                    // Ratatui resets wide-glyph continuation cells; the terminal paints
                    // those columns with the leading glyph's background.
                    let background = if index % usize::from(width) > 0
                        && unicode_width::UnicodeWidthStr::width(buffer[index - 1].symbol()) > 1
                    {
                        rgb(buffer[index - 1].bg, base)
                    } else {
                        rgb(cell.bg, base)
                    };
                    serde_json::json!({
                        "text": cell.symbol(), "fg": rgb(cell.fg,[214,223,231]), "bg": background,
                        "bold": cell.modifier.contains(ratatui::style::Modifier::BOLD)
                    })
                })
                .collect::<Vec<_>>();
            std::fs::write(
                output.join(format!("{name}.json")),
                serde_json::to_vec(
                    &serde_json::json!({"width":width,"height":height,"cells":cells}),
                )
                .unwrap(),
            )
            .unwrap();
        }
    }

    #[test]
    fn model_identity_is_available_in_session_information() {
        let state = TuiState::new(metadata());
        assert!(super::metadata_text(&state).contains("Model: test-model"));
    }

    pub(super) fn metadata() -> TuiMetadata {
        TuiMetadata {
            access_context: Default::default(),
            thread_id: "thread".to_owned(),
            session_id: "session".to_owned(),
            repository_root: "repo".to_owned(),
            model_identity: "test-model".to_owned(),
            model_presentation: Some(crate::app_config::ModelPresentation {
                name: "test-model".to_owned(),
                reasoning: codebase_agent::ReasoningPolicy::Off,
            }),
            model_profiles: Vec::new(),
            restored_session: None,
            recovery_events: Vec::new(),
            initial_question: None,
        }
    }

    #[test]
    fn cancelled_turn_is_not_failed_and_clears_compacting_phase() {
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
            tokens: 80,
            input_capacity_tokens: 100,
            threshold_tokens: 75,
            source: ContextTokenSource::Estimated,
        });
        state.context_gauge.as_mut().unwrap().phase = ContextGaugePhase::Compacting;
        state.finish_turn(Err(codebase_agent::TurnError::Cancelled));
        assert!(matches!(state.activity.phase, super::RunPhase::Cancelled));
        assert!(!state.conversation.last().unwrap().starts_with("Error"));
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::AtThreshold
        );
    }

    #[test]
    fn clicking_input_restores_editing_without_tab() {
        let mut state = state();
        render_at(&mut state, 140, 30);
        state.focus = Focus::Timeline;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 5,
            row: state.input_region.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        state.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Input);
        assert_eq!(state.input.text, "x");
    }

    #[test]
    fn timeline_click_uses_visible_list_offset_and_detail_click_reads_without_tab() {
        let mut state = state();
        state.timeline = (0..80)
            .map(|n| TimelineItem {
                summary: None,
                label: format!("event {n}"),
                call_id: Some((state.session_id.clone(), 7)),
            })
            .collect();
        state.selected_timeline = Some(79);
        state.conversation.tools.insert(
            (state.session_id.clone(), 7),
            ToolDetail {
                tool_name: "read_file".to_owned(),
                output: Some("line\n".repeat(100)),
                ..ToolDetail::default()
            },
        );
        render_at(&mut state, 140, 30);
        let first_visible = state.timeline_list.offset();
        assert!(first_visible > 0);
        let timeline = state.regions.timeline;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: timeline.x + 2,
            row: timeline.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.selected_timeline, Some(first_visible + 1));
        assert_eq!(state.focus, Focus::Timeline);
        assert!(!state.timeline_follow);
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        render_at(&mut state, 140, 30);
        state.focus = Focus::Input;
        let detail = state.regions.detail;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: detail.x + 2,
            row: detail.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.focus, Focus::Detail);
        state.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        assert!(state.detail_scroll.offset() > 0);
        let selected = state.selected_timeline;
        state.focus = Focus::Input;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: detail.x + 2,
            row: detail.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.focus, Focus::Input);
        assert_eq!(state.selected_timeline, selected);
    }

    #[test]
    fn tab_cycles_visible_regions_and_short_detail_has_a_return_path() {
        let mut state = state();
        render_at(&mut state, 140, 30);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        render_at(&mut state, 140, 30);
        assert_eq!(state.focus, Focus::Detail);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Input);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Timeline);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Detail);
        render_at(&mut state, 140, 18);
        assert_eq!(state.regions.timeline.height, 0);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Detail);
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Timeline);
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Input);
    }

    #[tokio::test]
    async fn new_trace_preserves_old_selection_and_detail_until_explicit_latest() {
        struct Model;
        impl codebase_agent::Model for Model {
            async fn sample(
                &mut self,
                _: codebase_agent::ModelRequest,
            ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
                Ok(codebase_agent::ModelResponse::final_text("answer"))
            }
        }
        let mut agent = codebase_agent::Agent::new(
            Model,
            codebase_agent::AgentLimits::new(1, 1_000_000).unwrap(),
            codebase_agent::SessionIdentity::new("thread", "session").unwrap(),
        );
        agent.run_turn("question").await.unwrap();
        let records = agent.trace_records();
        let mut reading_latest = state();
        reading_latest.observe(codebase_agent::RunObservation::Trace(records[0].clone()));
        render_at(&mut reading_latest, 100, 30);
        reading_latest.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        reading_latest.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!reading_latest.timeline_follow);
        reading_latest.observe(codebase_agent::RunObservation::Trace(records[1].clone()));
        assert_eq!(reading_latest.selected_timeline, Some(0));
        assert_eq!(reading_latest.focus, Focus::Detail);
        reading_latest.finish_turn(Err(codebase_agent::TurnError::Cancelled));
        assert_eq!(reading_latest.focus, Focus::Detail);
        let mut state = state();
        state.observe(codebase_agent::RunObservation::Trace(records[0].clone()));
        state.select_timeline(0);
        state.detail_expanded = true;
        state.detail_scroll.set_dimensions(100, 10);
        state.detail_scroll.scroll_up(20);
        let offset = state.detail_scroll.offset();
        state.observation_mode = super::ObservationMode::Hidden;
        for record in &records[1..] {
            state.observe(codebase_agent::RunObservation::Trace(record.clone()));
        }
        assert_eq!(state.selected_timeline, Some(0));
        assert_eq!(state.timeline_unread, records.len() - 1);
        assert!(state.detail_expanded);
        assert_eq!(state.detail_scroll.offset(), offset);
        render_at(&mut state, 140, 30);
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        render_at(&mut state, 140, 30);
        assert_eq!(state.selected_timeline, Some(0));
        let latest = state.timeline_latest_region;
        assert!(latest.width > 0);
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: latest.x,
            row: latest.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(state.timeline_follow);
        assert_eq!(state.selected_timeline, Some(records.len() - 1));
        assert_eq!(state.timeline_unread, 0);
        state.select_timeline(0);
        state.handle_key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
        assert!(state.timeline_follow);
    }

    #[test]
    fn clicks_respect_modals_and_new_press_clears_old_drag_capture() {
        let mut state = state();
        render_at(&mut state, 140, 30);
        state.focus = Focus::Timeline;
        state.scroll_drag = Some(test_drag());
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 3,
            row: state.input_region.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.scroll_drag, None);
        assert_eq!(state.focus, Focus::Input);
        state.open_sessions(Vec::new());
        let timeline = state.regions.timeline;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: timeline.x + 2,
            row: timeline.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.focus, Focus::Input);
        state.sessions = None;
        state.detail_expanded = true;
        render_at(&mut state, 140, 30);
        state.timeline_follow = true;
        let detail = state.regions.detail;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: detail.x + 2,
            row: detail.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!state.timeline_follow);
        state.running = true;
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert_eq!(state.focus, Focus::Detail);
        assert!(state.detail_expanded);
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            UiAction::Exit
        ));
    }

    #[test]
    fn preferences_survive_tui_recreation_without_carrying_session_content() {
        let mut preferences = super::TuiPreferences::default();
        let mut blank = TuiState::with_preferences(metadata(), &mut preferences);
        blank.managed_commands = true;
        render_at(&mut blank, 140, 30);
        blank.handle_event_with_preferences(
            Event::Key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE)),
            &mut preferences,
        );
        assert_eq!(preferences.observation_mode, super::ObservationMode::Hidden);
        blank.input = "first question".to_owned().into();
        assert!(matches!(
            blank.handle_event_with_preferences(
                Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                &mut preferences
            ),
            UiAction::Submit(_)
        ));
        for command in ["/new", "/sessions"] {
            let mut session = TuiState::with_preferences(metadata(), &mut preferences);
            assert_eq!(session.observation_mode, super::ObservationMode::Hidden);
            assert!(session.timeline.is_empty());
            assert!(session.conversation.tools.is_empty());
            assert!(session.conversation.is_empty());
            assert!(session.timeline_follow);
            assert!(!session.detail_expanded);
            session.managed_commands = true;
            session.input = command.to_owned().into();
            session.handle_event_with_preferences(
                Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                &mut preferences,
            );
            if command == "/sessions" {
                let path = std::path::PathBuf::from("other-thread.jsonl");
                session.open_sessions(vec![SessionListItem {
                    path: path.clone(),
                    label: "other".to_owned(),
                    detail: String::new(),
                    search_text: String::new(),
                    available: true,
                    current: false,
                }]);
                assert!(
                    matches!(session.handle_event_with_preferences(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), &mut preferences), UiAction::SwitchConversation(selected) if selected == path)
                );
                assert_eq!(preferences.observation_mode, super::ObservationMode::Hidden);
            }
        }
        let mut new_process =
            TuiState::with_preferences(metadata(), &mut super::TuiPreferences::default());
        render_at(&mut new_process, 140, 30);
        assert_eq!(new_process.observation_mode, super::ObservationMode::Auto);
    }

    #[test]
    fn ordinary_width_has_full_conversation_and_no_hidden_tab_target() {
        let mut state = state();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        assert_eq!(state.regions.conversation.width, 100);
        assert_eq!(state.regions.timeline.width, 0);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Input);
    }

    fn render_at(state: &mut TuiState, width: u16, height: u16) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
    }

    #[test]
    fn observation_mode_respects_manual_hide_and_keeps_input_state() {
        let mut state = state();
        state.input = "draft".to_owned().into();
        render_at(&mut state, 132, 30);
        assert_eq!(state.regions.timeline.width, 40);
        assert_eq!(state.regions.conversation.width, 92);
        assert_eq!(state.regions.detail, Rect::default());
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        render_at(&mut state, 90, 30);
        render_at(&mut state, 150, 30);
        assert_eq!(state.regions.conversation.width, 150);
        assert_eq!(state.regions.timeline, Rect::default());
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT));
        assert_eq!(state.regions.timeline.width, 40);
        assert_eq!(state.focus, Focus::Input);
        assert_eq!(state.input.text, "draft");
    }

    #[test]
    fn narrow_observation_replaces_only_body_and_navigation_reveals_conversation() {
        let mut state = state();
        state.conversation.push("long line ".repeat(600));
        render_at(&mut state, 90, 30);
        state.conversation_scroll.page_up();
        let offset = state.conversation_scroll.offset();
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        render_at(&mut state, 90, 30);
        assert_eq!(state.regions.conversation, Rect::default());
        assert_eq!(
            state.regions.timeline,
            Rect::new(0, 4, 90, state.body_area.height - 3)
        );
        assert_eq!(state.conversation_scroll.offset(), offset);
        render_at(&mut state, 60, 20);
        state.handle_key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
        assert_eq!(state.regions.conversation.width, 60);
        assert_eq!(
            state.conversation_scroll.viewport_lines,
            usize::from(state.regions.conversation.height.saturating_sub(2))
        );
        assert!(state.conversation_scroll.follows_tail());
        assert_eq!(
            state.conversation_scroll.offset(),
            state.conversation_scroll.max_offset
        );
    }

    #[test]
    fn short_observation_details_replace_timeline_and_remain_navigable() {
        let mut state = state();
        render_at(&mut state, 90, 18);
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        render_at(&mut state, 90, 18);
        assert_eq!(state.regions.timeline, Rect::default());
        assert_eq!(state.regions.detail.height, 7);
        state.detail_scroll.set_dimensions(100, 8);
        state.detail_scroll.jump_to_start();
        state.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        assert_eq!(state.detail_scroll.offset(), 6);
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(state.regions.detail, Rect::default());
        assert_eq!(state.regions.timeline.height, 7);
    }

    #[test]
    fn modal_and_layout_changes_invalidate_mouse_drag() {
        let mut state = state();
        render_at(&mut state, 100, 30);
        state.conversation_scroll.set_dimensions(100, 20);
        state.conversation_scroll.jump_to_start();
        state.scroll_drag = Some(test_drag());
        state.open_sessions(Vec::new());
        assert_eq!(state.scroll_drag, None);
        state.scroll_drag = Some(test_drag());
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 99,
            row: 20,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.conversation_scroll.offset(), 0);
        assert_eq!(state.scroll_drag, None);
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        assert_eq!(state.observation_mode, super::ObservationMode::Auto);
        state.sessions = None;
        state.scroll_drag = Some(test_drag());
        state.handle_event(Event::Resize(140, 30));
        assert_eq!(state.scroll_drag, None);
        state.scroll_drag = Some(test_drag());
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        assert_eq!(state.scroll_drag, None);
    }

    #[test]
    fn auto_hide_returns_observation_focus_to_input() {
        let mut state = state();
        render_at(&mut state, 140, 30);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Timeline);
        render_at(&mut state, 100, 30);
        assert_eq!(state.focus, Focus::Input);
        assert_eq!(state.regions.timeline, Rect::default());
    }

    #[test]
    fn shell_blends_with_observed_host_gutter_and_footer_has_vertical_space() {
        use ratatui::style::Color;
        let mut state = state();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let buffer = terminal.backend().buffer();
        // User screenshot's native gutter: #0c0c0c. Unoccupied shell cells must blend.
        for (x, y) in [(0, 0), (99, 0), (0, 12), (99, 12), (0, 29), (99, 29)] {
            assert_eq!(buffer[(x, y)].bg, Color::Rgb(12, 12, 12));
        }
        assert_eq!(state.input_region.bottom(), 27);
        assert!(buffer[(2, 28)].symbol() == "E");
        assert_eq!(buffer[(2, 29)].symbol(), " ");
        assert_eq!(buffer[(0, 1)].symbol(), " ");
    }

    #[test]
    fn help_spacing_and_complete_key_hints_adapt_to_size_and_state() {
        for width in [12, 24, 40, 60, 100, 150] {
            for height in [9, 12, 16, 30] {
                for focus in [
                    Focus::Input,
                    Focus::Timeline,
                    Focus::Detail,
                    Focus::Metadata,
                ] {
                    let mut state = state();
                    state.focus = focus;
                    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                    let area = Rect::new(
                        0,
                        height - super::help_height(height),
                        width,
                        super::help_height(height),
                    );
                    terminal
                        .draw(|frame| super::draw_help(frame, area, &state))
                        .unwrap();
                    let buffer = terminal.backend().buffer();
                    let text_row = area.y + u16::from(area.height >= 3);
                    let text = (0..width)
                        .map(|x| buffer[(x, text_row)].symbol())
                        .collect::<String>();
                    assert!(
                        text.contains(if focus == Focus::Metadata {
                            "F3"
                        } else {
                            "Enter"
                        }),
                        "{width}x{height}: {text}"
                    );
                    assert_eq!(buffer[(0, text_row)].symbol(), " ");
                    assert_eq!(buffer[(width - 1, text_row)].symbol(), " ");
                    if area.height >= 2 {
                        assert!((0..width).all(|x| buffer[(x, height - 1)].symbol() == " "));
                    }
                    if area.height >= 3 {
                        assert!((0..width).all(|x| buffer[(x, area.y)].symbol() == " "));
                    }
                    state.begin_turn("question".to_owned());
                    terminal
                        .draw(|frame| super::draw_help(frame, area, &state))
                        .unwrap();
                    let text = (0..width)
                        .map(|x| terminal.backend().buffer()[(x, text_row)].symbol())
                        .collect::<String>();
                    assert!(text.contains("Esc"));
                }
            }
        }
    }

    #[test]
    fn small_sizes_render_safely_and_input_stays_at_bottom_when_usable() {
        for width in [0, 1, 11, 12, 40, 132] {
            for height in [0, 1, 8, 9, 10, 20] {
                let mut state = state();
                state.input = "draft".to_owned().into();
                state.observation_mode = super::ObservationMode::Open;
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                if width >= 12 && height >= 9 {
                    assert_eq!(
                        state.input_region,
                        Rect::new(0, height - 3 - super::help_height(height), width, 3)
                    );
                    assert_eq!(
                        terminal.backend().buffer()[(2, height - 2 - super::help_height(height))]
                            .symbol(),
                        ">"
                    );
                    assert!(state.regions.timeline.bottom() <= height - 4);
                } else {
                    assert_eq!(state.regions, TuiRegions::default());
                }
            }
        }
    }

    #[tokio::test]
    async fn esc_signals_cancellation_without_waiting_for_the_ui_loop() {
        let cancellation = TurnCancellation::new();
        let active = Arc::new(Mutex::new(Some(cancellation.clone())));
        let (sender, source) = unbounded();
        let mut reader = EventReader::from_stream(source, active);
        sender
            .unbounded_send(Ok(Event::Key(KeyEvent::new(
                KeyCode::Char('c'),
                KeyModifiers::CONTROL,
            ))))
            .unwrap();
        assert!(matches!(
            reader.events.next().await,
            Some(Ok(Event::Key(_)))
        ));
        assert!(!cancellation.is_cancelled());
        sender
            .unbounded_send(Ok(Event::Key(KeyEvent::new(
                KeyCode::Esc,
                KeyModifiers::NONE,
            ))))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while !cancellation.is_cancelled() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(matches!(
            reader.events.next().await,
            Some(Ok(Event::Key(_)))
        ));
    }

    #[test]
    fn input_submits_only_when_idle_and_ctrl_q_exits_only_when_idle() {
        let mut state = state();
        state.input = "question".to_owned().into();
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
    fn ctrl_c_exits_tui_even_during_a_turn_but_esc_does_not() {
        let mut state = state();
        state.begin_turn("question".to_owned());
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            UiAction::Exit
        ));
        state.running = false;
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            UiAction::Exit
        ));
    }

    #[test]
    fn context_gauge_tracks_measurement_warning_and_compaction_states() {
        let mut state = state();
        state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
            tokens: 100_000,
            input_capacity_tokens: 936_000,
            threshold_tokens: 800_000,
            source: codebase_agent::ContextTokenSource::Estimated,
        });
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::Normal
        );

        state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
            tokens: 650_000,
            input_capacity_tokens: 936_000,
            threshold_tokens: 800_000,
            source: codebase_agent::ContextTokenSource::Hybrid,
        });
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::Approaching
        );

        state.observe_context(&codebase_agent::TraceEvent::CompactionStarted {
            history_entries: 12,
            before_tokens: Some(810_000),
            before_bytes: 2_000_000,
        });
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::Compacting
        );

        state.observe_context(&codebase_agent::TraceEvent::CompactionSucceeded {
            history_entries_before: 12,
            history_entries_after: 1,
            before_tokens: Some(810_000),
            after_tokens: Some(42_000),
            before_bytes: 2_000_000,
            after_bytes: 100_000,
            checkpoint_sequence: 30,
        });
        let gauge = state.context_gauge.unwrap();
        assert_eq!(gauge.tokens, 42_000);
        assert_eq!(gauge.phase, ContextGaugePhase::Normal);
        assert_eq!(gauge.source, codebase_agent::ContextTokenSource::Estimated);
    }

    #[test]
    fn header_renders_context_capacity_threshold_percentage_and_source() {
        let mut state = state();
        state.observe_context(&codebase_agent::TraceEvent::ContextTokensMeasured {
            tokens: 650_000,
            input_capacity_tokens: 936_000,
            threshold_tokens: 800_000,
            source: codebase_agent::ContextTokenSource::Hybrid,
        });
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();

        terminal.draw(|frame| draw(frame, &mut state)).unwrap();

        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(rendered.contains("Context 650.0K / 936.0K"));
        let metadata = super::metadata_text(&state);
        assert!(rendered.contains("69.4%"));
        assert!(metadata.contains("compact at 800.0K"));
        assert!(metadata.contains("Hybrid"));
        assert!(metadata.contains("Approaching"));
        assert!(metadata.contains("auto-compaction will run at threshold"));
        assert!(metadata.contains("/new starts empty"));
    }

    #[test]
    fn session_activity_is_rendered_relatively_and_degrades_when_unknown() {
        let now = UNIX_EPOCH + Duration::from_secs(10_000);

        assert_eq!(
            format_session_activity(Some(now - Duration::from_secs(125)), now),
            "2m ago"
        );
        assert_eq!(format_session_activity(None, now), "activity unknown");
    }

    #[test]
    fn conversation_scroll_is_available_without_leaving_input() {
        let mut state = state();
        state.conversation_scroll.set_dimensions(40, 10);
        state.conversation_scroll.jump_to_end();

        state.handle_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));

        assert_eq!(state.focus, Focus::Input);
        assert_eq!(state.conversation_scroll.offset(), 22);
        assert!(!state.conversation_scroll.follows_tail());
    }

    #[test]
    fn tab_only_switches_between_input_and_timeline() {
        let mut state = state();
        state.body_area = Rect::new(0, 0, 140, 20);
        state.update_regions();

        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Timeline);

        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.focus, Focus::Input);
    }

    #[test]
    fn conversation_navigation_remains_available_while_a_turn_runs() {
        let mut state = state();
        state.conversation_scroll.set_dimensions(40, 10);
        state.conversation_scroll.jump_to_end();
        state.running = true;

        state.handle_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
        assert_eq!(state.conversation_scroll.offset(), 22);

        state.handle_key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
        assert_eq!(state.conversation_scroll.offset(), 30);
        assert!(state.conversation_scroll.follows_tail());
    }

    #[test]
    fn conversation_scroll_follows_new_content_until_the_user_scrolls_up() {
        let mut viewport = ScrollViewport::new_following_tail();
        viewport.set_dimensions(20, 8);
        assert_eq!(viewport.offset(), 12);

        viewport.set_dimensions(25, 8);
        assert_eq!(viewport.offset(), 17);

        viewport.scroll_up(1);
        viewport.set_dimensions(30, 8);
        assert_eq!(viewport.offset(), 16);
        assert!(!viewport.follows_tail());

        viewport.jump_to_end();
        viewport.set_dimensions(35, 8);
        assert_eq!(viewport.offset(), 27);
        assert!(viewport.follows_tail());
    }

    #[test]
    fn scrolling_an_empty_view_does_not_disable_future_tail_following() {
        let mut viewport = ScrollViewport::new_following_tail();
        viewport.set_dimensions(1, 8);

        viewport.scroll_up(3);
        viewport.set_dimensions(20, 8);

        assert_eq!(viewport.offset(), 12);
        assert!(viewport.follows_tail());
    }

    #[test]
    fn mouse_wheel_scrolls_the_region_under_the_pointer() {
        let mut state = state();
        state.regions = TuiRegions {
            conversation: Rect::new(0, 0, 40, 20),
            timeline: Rect::new(40, 0, 40, 10),
            detail: Rect::new(40, 10, 40, 10),
        };
        state.conversation_scroll.set_dimensions(40, 10);
        state.conversation_scroll.jump_to_end();
        state.detail_scroll.set_dimensions(30, 8);
        state.detail_scroll.jump_to_end();
        state.timeline = (0..8)
            .map(|index| TimelineItem {
                summary: None,
                label: format!("event {index}"),
                call_id: None,
            })
            .collect();
        state.selected_timeline = Some(4);

        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.conversation_scroll.offset(), 27);

        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 50,
            row: 5,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.selected_timeline, Some(3));

        state.detail_scroll.set_dimensions(30, 8);
        state.detail_scroll.jump_to_end();
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 50,
            row: 15,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.detail_scroll.offset(), 19);
    }

    #[test]
    fn reflow_keeps_the_top_source_text_in_view() {
        let mut state = state();
        state
            .conversation
            .push((0..500).map(|n| format!("{n:04} ")).collect());
        render_at(&mut state, 100, 20);
        state.conversation_scroll.jump_to_start();
        state.conversation_scroll.scroll_down(10);
        render_at(&mut state, 100, 20);
        render_at(&mut state, 50, 20);
        assert_eq!(state.conversation_scroll.offset(), 20);
    }

    #[test]
    fn conversation_rendering_reaches_beyond_u16_lines() {
        let mut state = state();
        state
            .conversation
            .push((0..70_000).map(|n| format!("row {n}\n")).collect());
        state.conversation.push("FINAL MARKER".to_owned());
        let mut terminal = Terminal::new(TestBackend::new(40, 20)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(rendered.contains("FINAL MARKER"));
    }

    #[test]
    fn unicode_anchor_does_not_drift_across_repeated_reflows_and_height_changes() {
        let mut state = state();
        state
            .conversation
            .push("中文🙂 e\u{301} alpha\n\ncheckpoint\n".repeat(100));
        render_at(&mut state, 100, 24);
        state.conversation_scroll.jump_to_start();
        state.conversation_scroll.scroll_down(23);
        render_at(&mut state, 100, 24);
        let anchor = state.conversation_layout.anchor.unwrap();
        for _ in 0..5 {
            for (width, height) in [(31, 15), (140, 30), (75, 40), (100, 24)] {
                render_at(&mut state, width, height);
                assert_eq!(state.conversation_layout.anchor, Some(anchor));
                let line = &state.conversation_layout.lines[state.conversation_scroll.offset];
                assert!(line.position <= anchor);
                assert!(state.conversation[anchor.entry].is_char_boundary(anchor.byte));
            }
        }
        assert_eq!(state.conversation_scroll.offset(), 23);
    }

    #[test]
    fn source_lines_preserve_empty_messages_newlines_and_message_separators() {
        let entries = vec!["A\n\n中🙂\n".to_owned(), String::new(), "tail".to_owned()];
        let expected = wrap_conversation(&entries.join("\n\n"), 3);
        let lines = super::conversation_lines(&entries, 3);
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.clone())
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            lines
                .windows(2)
                .all(|pair| pair[0].position < pair[1].position)
        );
        let mut state = state();
        state.conversation = entries.into();
        state.conversation.push("more\n".repeat(100));
        render_at(&mut state, 12, 12);
        state.conversation_scroll.jump_to_start();
        state.conversation_scroll.scroll_down(4);
        render_at(&mut state, 12, 12);
        let anchor = state.conversation_layout.anchor;
        render_at(&mut state, 25, 12);
        render_at(&mut state, 12, 12);
        assert_eq!(state.conversation_layout.anchor, anchor);
        assert_eq!(state.conversation_scroll.offset(), 4);
    }

    #[test]
    fn hidden_conversation_preserves_anchor_and_reports_appended_entries_once() {
        let mut state = state();
        state.conversation.push("read this 中文 line\n".repeat(100));
        render_at(&mut state, 90, 20);
        state.conversation_scroll.jump_to_start();
        state.conversation_scroll.scroll_down(15);
        render_at(&mut state, 90, 20);
        let anchor = state.conversation_layout.anchor;
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        render_at(&mut state, 40, 15);
        state.conversation.push("new reply".to_owned());
        render_at(&mut state, 50, 15);
        assert_eq!(state.conversation_layout.anchor, anchor);
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        render_at(&mut state, 50, 15);
        assert_eq!(state.conversation_layout.anchor, anchor);
        assert_eq!(state.conversation_unread, 1);
        render_at(&mut state, 90, 20);
        assert_eq!(state.conversation_unread, 1);
        assert_eq!(state.conversation_scroll.offset(), 15);
        let latest = state.latest_region;
        assert!(latest.width > 0);
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: latest.x,
            row: latest.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(state.conversation_scroll.follow_tail);
        assert_eq!(state.conversation_unread, 0);
        assert_eq!(state.conversation_layout.anchor, None);
        state.conversation.push("another reply".to_owned());
        render_at(&mut state, 40, 20);
        assert_eq!(
            state.conversation_scroll.offset(),
            state.conversation_scroll.max_offset
        );
        assert_eq!(state.latest_region, Rect::default());
    }

    #[test]
    fn explicit_home_replaces_preserved_anchor_even_when_offset_is_already_zero() {
        let mut state = state();
        state.conversation.push("line\n".repeat(30));
        render_at(&mut state, 50, 20);
        state.conversation_scroll.jump_to_start();
        state.conversation_scroll.scroll_down(10);
        render_at(&mut state, 50, 20);
        render_at(&mut state, 50, 100);
        assert_eq!(state.conversation_scroll.offset(), 0);
        assert!(state.conversation_layout.anchor.unwrap().byte > 0);
        state.handle_key(KeyEvent::new(KeyCode::Home, KeyModifiers::CONTROL));
        render_at(&mut state, 50, 100);
        render_at(&mut state, 50, 20);
        assert_eq!(state.conversation_scroll.offset(), 0);
        assert_eq!(state.conversation_layout.anchor.unwrap().byte, 0);
    }

    #[test]
    fn shrinking_history_falls_back_safely_and_ctrl_end_matches_latest_click() {
        let mut state = state();
        state.conversation = vec!["first\n".repeat(100), "second\n".repeat(100)].into();
        render_at(&mut state, 90, 20);
        state.conversation_scroll.page_up();
        render_at(&mut state, 90, 20);
        state.conversation.truncate(1);
        render_at(&mut state, 50, 20);
        assert!(state.conversation_scroll.offset() <= state.conversation_scroll.max_offset);
        state.handle_key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
        assert!(state.conversation_scroll.follow_tail);
        assert_eq!(state.conversation_unread, 0);
        state.conversation.clear();
        render_at(&mut state, 100, 20);
        assert_eq!(state.conversation_scroll.offset(), 0);
    }

    #[test]
    fn grabbing_scrollbar_thumb_does_not_move_content() {
        let mut state = state();
        state.regions.conversation = Rect::new(0, 0, 40, 22);
        state.conversation_scroll.set_dimensions(100, 20);
        state.conversation_scroll.jump_to_start();
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 39,
            row: 2,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.conversation_scroll.offset(), 0);
    }

    fn test_drag() -> super::ScrollDrag {
        let mut viewport = ScrollViewport::new_following_tail();
        viewport.set_dimensions(100, 20);
        super::ScrollDrag::begin(
            1,
            0,
            super::ScrollbarGeometry::new(Rect::new(0, 0, 40, 22), viewport).unwrap(),
        )
    }

    fn mouse(state: &mut TuiState, kind: MouseEventKind, row: u16) {
        state.handle_mouse(MouseEvent {
            kind,
            column: 39,
            row,
            modifiers: KeyModifiers::NONE,
        });
    }

    #[test]
    fn conversation_scrollbar_track_pages_and_thumb_drag_reaches_endpoints() {
        let mut state = state();
        state.regions.conversation = Rect::new(0, 0, 40, 22);
        state.conversation_scroll.set_dimensions(100, 20);
        state.conversation_scroll.jump_to_start();
        mouse(&mut state, MouseEventKind::Down(MouseButton::Left), 10);
        assert_eq!(state.conversation_scroll.offset(), 18);
        assert!(state.scroll_drag.is_none());
        mouse(&mut state, MouseEventKind::Down(MouseButton::Left), 1);
        assert_eq!(state.conversation_scroll.offset(), 0);
        mouse(&mut state, MouseEventKind::Down(MouseButton::Left), 3);
        assert!(state.scroll_drag.is_some());
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 19);
        assert_eq!(state.conversation_scroll.offset(), 80);
        assert!(state.conversation_scroll.follows_tail());
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 3);
        assert_eq!(state.conversation_scroll.offset(), 0);
        mouse(&mut state, MouseEventKind::Up(MouseButton::Left), 3);
        assert!(state.scroll_drag.is_none());
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 19);
        assert_eq!(state.conversation_scroll.offset(), 0);
    }

    #[test]
    fn scrollbar_grab_preserves_every_thumb_row_and_unquantized_offset() {
        for offset in [0, 1, 37, 79, 80] {
            let mut state = state();
            state.regions.conversation = Rect::new(0, 0, 40, 22);
            state.conversation_scroll.set_dimensions(100, 20);
            state.conversation_scroll.offset = offset;
            let geometry = super::ScrollbarGeometry::new(
                state.regions.conversation,
                state.conversation_scroll,
            )
            .unwrap();
            for row in geometry.track.y + geometry.thumb_start
                ..geometry.track.y + geometry.thumb_start + geometry.thumb_len
            {
                mouse(&mut state, MouseEventKind::Down(MouseButton::Left), row);
                mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), row);
                assert_eq!(state.conversation_scroll.offset(), offset);
            }
        }
    }

    #[test]
    fn scrollbar_overshoot_rebases_so_reversing_responds_immediately() {
        let mut state = state();
        state.regions.conversation = Rect::new(0, 0, 40, 22);
        state.conversation_scroll.set_dimensions(100, 20);
        state.conversation_scroll.jump_to_start();
        mouse(&mut state, MouseEventKind::Down(MouseButton::Left), 2);
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 60);
        assert_eq!(state.conversation_scroll.offset(), 80);
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 59);
        assert_eq!(state.conversation_scroll.offset(), 75);
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 0);
        assert_eq!(state.conversation_scroll.offset(), 0);
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 1);
        assert_eq!(state.conversation_scroll.offset(), 5);
    }

    #[test]
    fn scrollbar_geometry_matches_rendered_endpoints_and_degenerate_views() {
        let mut viewport = ScrollViewport::new_following_tail();
        for (content, visible) in [(0, 0), (10, 0), (0, 10), (10, 10)] {
            viewport.set_dimensions(content, visible);
            assert!(super::ScrollbarGeometry::new(Rect::new(0, 0, 40, 22), viewport).is_none());
        }
        viewport.set_dimensions(100, 20);
        for height in 0..=3 {
            let geometry = super::ScrollbarGeometry::new(Rect::new(0, 0, 40, height), viewport);
            assert_eq!(geometry.is_some(), height == 3);
        }
        let mut state = state();
        state.conversation.push(
            (0..100)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let mut terminal = Terminal::new(TestBackend::new(40, 22)).unwrap();
        terminal
            .draw(|frame| draw_body(frame, frame.area(), &mut state))
            .unwrap();
        let bottom =
            super::ScrollbarGeometry::new(state.regions.conversation, state.conversation_scroll)
                .unwrap();
        assert_eq!(bottom.thumb_start + bottom.thumb_len, bottom.track.height);
        assert_eq!(terminal.backend().buffer()[(39, 20)].symbol(), "\u{2588}");
        state.conversation_scroll.jump_to_start();
        terminal
            .draw(|frame| draw_body(frame, frame.area(), &mut state))
            .unwrap();
        assert_eq!(terminal.backend().buffer()[(39, 1)].symbol(), "\u{2588}");
        assert_eq!(terminal.backend().buffer()[(39, 20)].symbol(), "\u{2502}");
    }

    #[test]
    fn content_range_change_invalidates_scrollbar_capture() {
        let mut state = state();
        state.regions.conversation = Rect::new(0, 0, 40, 22);
        state.conversation_scroll.set_dimensions(100, 20);
        state.conversation_scroll.jump_to_start();
        mouse(&mut state, MouseEventKind::Down(MouseButton::Left), 2);
        state.conversation_scroll.set_dimensions(120, 20);
        mouse(&mut state, MouseEventKind::Drag(MouseButton::Left), 8);
        assert_eq!(state.conversation_scroll.offset(), 0);
        assert!(state.scroll_drag.is_none());
    }

    #[test]
    fn tool_body_stays_collapsed_until_the_selected_trace_is_expanded() {
        let mut state = state();
        let call_id = 7;
        state.conversation.tools.insert(
            (state.session_id.clone(), call_id),
            ToolDetail {
                tool_name: "read_file".to_owned(),
                arguments: Some("private arguments".to_owned()),
                output: Some("private output".to_owned()),
                is_error: false,
            },
        );
        state.timeline.push(TimelineItem {
            summary: None,
            label: "tool finished".to_owned(),
            call_id: Some((state.session_id.clone(), call_id)),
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
    fn long_detail_uses_prewrapped_dimensions_and_opens_at_top() {
        let mut state = state();
        state.observation_mode = super::ObservationMode::Open;
        let output = (0..30)
            .map(|line| format!("output words that wrap across the detail pane {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        state.conversation.tools.insert(
            (state.session_id.clone(), 7),
            ToolDetail {
                tool_name: "read_file".to_owned(),
                arguments: Some("path with several spaced arguments".to_owned()),
                output: Some(output),
                is_error: false,
            },
        );
        state.timeline.push(TimelineItem {
            summary: None,
            label: "tool finished".to_owned(),
            call_id: Some((state.session_id.clone(), 7)),
        });
        state.selected_timeline = Some(0);
        state.focus = Focus::Timeline;
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        let area = Rect::new(0, 0, 80, 20);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        terminal
            .draw(|frame| draw_body(frame, area, &mut state))
            .unwrap();

        let detail = state.selected_detail().unwrap();
        let text = format!(
            "Session: {}\nCall: 7\ntool: {}\narguments:\n{}\n\noutput:\n{}",
            state.session_id,
            detail.tool_name,
            detail.arguments.as_deref().unwrap(),
            detail.output.as_deref().unwrap()
        );
        let expected_lines =
            wrap_conversation(&text, state.regions.detail.width.saturating_sub(2)).len();

        assert_eq!(state.detail_scroll.content_lines, expected_lines);
        assert!(state.detail_scroll.max_offset > 0);
        assert_eq!(state.detail_scroll.offset(), 0);
        assert!(!state.detail_scroll.follows_tail());
    }

    #[test]
    fn restored_normal_tool_summaries_do_not_clutter_conversation() {
        let mut metadata = TuiMetadata {
            access_context: Default::default(),
            thread_id: "thread".to_owned(),
            session_id: "new-session".to_owned(),
            repository_root: "repo".to_owned(),
            model_identity: "test-model".to_owned(),
            model_presentation: Some(crate::app_config::ModelPresentation {
                name: "test-model".to_owned(),
                reasoning: codebase_agent::ReasoningPolicy::Off,
            }),
            model_profiles: Vec::new(),
            restored_session: None,
            recovery_events: Vec::new(),
            initial_question: None,
        };
        metadata.restored_session = Some(RestoredSessionView {
            history_entries: 4,
            conversation: vec![
                RestoredConversationEntry::UserMessage("question".to_owned()),
                RestoredConversationEntry::ToolCalls { count: 1 },
                RestoredConversationEntry::ToolOutput { is_error: false },
                RestoredConversationEntry::AssistantMessage {
                    content: "answer".to_owned(),
                    delivered: true,
                },
                RestoredConversationEntry::CallOutcomeUnknown,
                RestoredConversationEntry::Interrupted,
            ],
            context: None,
        });
        let state = TuiState::new(metadata);
        let text = state.conversation.join("\n");
        assert!(!text.contains("Recovered tool activity"));
        assert!(!text.contains("Recovered tool output"));
        assert!(text.contains("question") && text.contains("answer"));
        assert!(text.contains("unknown") && text.contains("interrupted"));
    }

    fn recovered_tool_metadata() -> TuiMetadata {
        let mut metadata = metadata();
        let tool = |session: &str, name: &str, output: &str, sequence, unknown| {
            RestoredConversationEntry::ToolCall(codebase_agent::ThreadToolCall {
                session_id: session.to_owned(),
                sequence,
                turn_id: 1,
                step_id: Some(1),
                call_id: 1,
                tool_name: name.to_owned(),
                arguments: format!("{{\"path\":\"{name}.rs\"}}"),
                output: Some(output.to_owned()),
                is_error: unknown,
                outcome_unknown: unknown,
            })
        };
        metadata.restored_session = Some(RestoredSessionView {
            history_entries: 5,
            conversation: vec![
                RestoredConversationEntry::SessionBoundary("old-one".to_owned()),
                RestoredConversationEntry::UserMessage("程序入口在哪里？".to_owned()),
                tool("old-one", "read_file", "1: fn main() {}", 4, false),
                RestoredConversationEntry::AssistantMessage {
                    content: "入口位于 src/main.rs:1。".to_owned(),
                    delivered: true,
                },
                RestoredConversationEntry::CompactionBoundary { sequence: Some(8) },
                RestoredConversationEntry::SessionBoundary("old-two".to_owned()),
                RestoredConversationEntry::UserMessage("继续查找调用路径。".to_owned()),
                tool(
                    "old-two",
                    "search_text",
                    "CallOutcomeUnknown: result unknown after interruption",
                    11,
                    true,
                ),
                RestoredConversationEntry::CallOutcomeUnknown,
                RestoredConversationEntry::Interrupted,
                RestoredConversationEntry::AssistantMessage {
                    content: "这条回答尚未交付。".to_owned(),
                    delivered: false,
                },
            ],
            context: None,
        });
        metadata.recovery_events = vec![codebase_agent::ThreadRecoveryEvent::InterruptedRecorded {
            interrupted_session_id: "old-two".to_owned(),
            interrupted_turn_id: 1,
        }];
        metadata
    }

    #[tokio::test]
    async fn recovered_tool_details_are_scoped_collapsed_and_stable_during_live_activity() {
        use codebase_agent::*;
        struct Model(bool);
        impl codebase_agent::Model for Model {
            async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
                if self.0 {
                    return Ok(ModelResponse::final_text("done"));
                }
                self.0 = true;
                Ok(ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new("live"),
                    "list_files",
                    "{}",
                )))
            }
        }
        let mut state = TuiState::new(recovered_tool_metadata());
        assert!(!state.detail_expanded);
        assert!(
            state
                .conversation
                .iter()
                .all(|text| !text.contains("1: fn main()") && !text.contains("Recovered tool"))
        );
        let first = state
            .timeline
            .iter()
            .position(|item| item.call_id == Some(("old-one".to_owned(), 1)))
            .unwrap();
        let second = state
            .timeline
            .iter()
            .position(|item| item.call_id == Some(("old-two".to_owned(), 1)))
            .unwrap();
        assert!(first < second);
        assert!(state.timeline[second].label.contains("结果未知"));
        state.select_timeline(first);
        state.observation_mode = super::ObservationMode::Open;
        render_at(&mut state, 150, 38);
        state.focus = Focus::Timeline;
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(
            state.selected_detail().unwrap().output.as_deref(),
            Some("1: fn main() {}")
        );
        state.select_timeline(second);
        assert!(state.selected_detail().unwrap().is_error);
        assert_eq!(state.selected_detail().unwrap().tool_name, "search_text");
        state.select_timeline(first);
        let old_output = state.selected_detail().unwrap().output.clone();
        let (sender, mut receiver) = super::observation_channel();
        let mut agent = Agent::with_tool_executor(
            Model(false),
            ScriptedTool::respond_with(ToolResult::success("live output")),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("thread", "session").unwrap(),
        )
        .with_run_observer(sender);
        state.begin_turn("next".to_owned());
        agent.run_turn("next").await.unwrap();
        super::drain_ready_observations(&mut state, &mut receiver, 128);
        assert_eq!(state.selected_timeline, Some(first));
        assert_eq!(state.selected_detail().unwrap().output, old_output);
        assert_eq!(
            state
                .conversation
                .tools
                .get(&("session".to_owned(), 1))
                .unwrap()
                .output
                .as_deref(),
            Some("live output")
        );
        assert_eq!(state.conversation.tools.len(), 3);
        assert!(state.timeline_unread > 0);
        state.timeline_to_latest();
        assert!(state.timeline.last().unwrap().label.starts_with("实时"));
        assert!(state.timeline_follow);
    }

    #[test]
    fn restored_view_preserves_exception_markers_and_hides_bodies_until_expanded() {
        let mut state = TuiState::new(recovered_tool_metadata());
        state.observation_mode = super::ObservationMode::Open;
        let mut terminal = Terminal::new(TestBackend::new(150, 45)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(!text.contains("1: fn main()"));
        let conversation = state.conversation.join("\n")
            + &state
                .conversation_layout
                .lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
        for marker in [
            "历史已压缩",
            "checkpoint #8",
            "unknown",
            "interrupted",
            "not delivered",
            "session",
        ] {
            assert!(conversation.contains(marker), "missing {marker}");
        }
        state.select_timeline(
            state
                .timeline
                .iter()
                .position(|item| item.call_id.is_some())
                .unwrap(),
        );
        state.focus = Focus::Timeline;
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(text.contains("1: fn main()"));
        assert!(text.contains("old-one"));
    }

    #[test]
    fn recovery_events_are_visible_before_new_turn_events() {
        let state = TuiState::new(TuiMetadata {
            access_context: Default::default(),
            thread_id: "thread".to_owned(),
            session_id: "new-session".to_owned(),
            repository_root: "repo".to_owned(),
            model_identity: "test-model".to_owned(),
            model_presentation: Some(crate::app_config::ModelPresentation {
                name: "test-model".to_owned(),
                reasoning: codebase_agent::ReasoningPolicy::Off,
            }),
            model_profiles: Vec::new(),
            restored_session: Some(RestoredSessionView {
                history_entries: 3,
                conversation: vec![
                    RestoredConversationEntry::CompactionBoundary { sequence: Some(12) },
                    RestoredConversationEntry::UserMessage("follow-up".to_owned()),
                    RestoredConversationEntry::AssistantMessage {
                        content: "answer".to_owned(),
                        delivered: true,
                    },
                ],
                context: Some(RestoredContextState {
                    tokens: 420,
                    input_capacity_tokens: 900,
                    threshold_tokens: 800,
                    source: ContextTokenSource::Estimated,
                }),
            }),
            recovery_events: vec![codebase_agent::ThreadRecoveryEvent::InterruptedRecorded {
                interrupted_session_id: "old-session".to_owned(),
                interrupted_turn_id: 3,
            }],
            initial_question: None,
        });

        assert!(state.timeline[0].label.contains("历史事实"));
        let recovery = state
            .timeline
            .iter()
            .position(|item| item.label.contains("recovery"))
            .unwrap();
        assert!(recovery > 0);
        assert!(state.timeline[recovery].label.contains("turn 3"));
        assert!(state.conversation[0].contains("3 model-visible history entries"));
        assert!(state.conversation[1].contains("历史已压缩"));
        assert!(state.conversation[1].contains("checkpoint #12"));
        assert_eq!(state.conversation[2], "You (recovered)\nfollow-up");
        assert_eq!(state.conversation[3], "Agent (recovered)\nanswer");
        assert!(state.conversation[4].contains("new-session"));
        assert_eq!(state.context_gauge.unwrap().tokens, 420);
    }

    #[test]
    fn conversation_scrollbar_appears_only_when_wrapped_content_overflows() {
        let area = Rect::new(0, 0, 30, 8);
        let viewport_lines = usize::from(area.height.saturating_sub(2));
        let content_width = area.width.saturating_sub(2);
        let mut viewport = ScrollViewport::new_following_tail();

        viewport.set_dimensions(
            wrap_conversation("short", content_width).len(),
            viewport_lines,
        );
        assert!(viewport.scrollbar_metrics().is_none());

        let long_conversation = (0..20)
            .map(|line| format!("conversation line {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        viewport.set_dimensions(
            wrap_conversation(&long_conversation, content_width).len(),
            viewport_lines,
        );
        viewport.jump_to_end();
        let metrics = viewport
            .scrollbar_metrics()
            .expect("overflowing conversation should display a scrollbar");
        assert_eq!(metrics.viewport_lines, 6);
        assert!(metrics.content_lines > metrics.viewport_lines);
        assert_eq!(metrics.position, viewport.max_offset);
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

    fn model_items() -> Vec<super::ModelListItem> {
        vec![
            super::ModelListItem {
                profile_name: "local".into(),
                model_identity: "local · qwen3.8-flash-next-iq2_xs · chat_completions".into(),
                current: true,
                unavailable_reason: None,
            },
            super::ModelListItem {
                profile_name: "other".into(),
                model_identity: "other / second-model / chat-completions".into(),
                current: false,
                unavailable_reason: None,
            },
            super::ModelListItem {
                profile_name: "missing-auth".into(),
                model_identity: "cloud / cloud-model / chat-completions".into(),
                current: false,
                unavailable_reason: Some("missing API key".into()),
            },
        ]
    }

    fn model_state() -> TuiState {
        let mut metadata = metadata();
        metadata.model_profiles = model_items();
        let mut state = TuiState::new(metadata);
        state.managed_commands = true;
        state
    }

    #[test]
    fn model_picker_preserves_draft_noops_current_and_rejects_unavailable() {
        let mut state = model_state();
        state.input = "draft\nsecond line".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.models.is_some());
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.models.is_none());
        assert_eq!(state.input.text, "draft\nsecond line");
        state.open_models();
        state.models.as_mut().unwrap().selected = 2;
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.models.is_some());
        assert!(
            state
                .models
                .as_ref()
                .unwrap()
                .error
                .as_deref()
                .unwrap()
                .contains("missing API key")
        );
        assert_eq!(state.model_identity, "test-model");
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(state.input.text, "draft\nsecond line");
        assert!(state.conversation.is_empty());
    }

    #[test]
    fn model_commands_are_local_in_managed_and_explicit_modes_and_busy_rejects() {
        for command in ["/models", "/model"] {
            for managed in [true, false] {
                let mut state = model_state();
                state.managed_commands = managed;
                state.input = command.to_owned().into();
                assert!(matches!(
                    state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                    UiAction::Continue
                ));
                assert!(state.models.is_some());
                assert!(state.input.text.is_empty());
                assert!(state.conversation.is_empty());
                if !managed {
                    assert!(
                        state
                            .models
                            .as_ref()
                            .unwrap()
                            .error
                            .as_deref()
                            .unwrap()
                            .contains("--profile")
                    );
                }
            }
        }
        let mut state = model_state();
        state.running = true;
        state.input = "busy draft".to_owned().into();
        state.handle_key(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE));
        assert!(state.models.is_none());
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(state.input.text, "busy draft");
        assert!(state.running);
    }

    #[test]
    fn local_other_local_switch_keeps_view_but_refreshes_session_and_context() {
        let mut preferences = super::TuiPreferences::default();
        let mut state = model_state();
        state.input = "draft\nkeep me".to_owned().into();
        state
            .conversation
            .push("answer from earlier turn".to_owned());
        state.observation_mode = super::ObservationMode::Hidden;
        state.conversation_scroll.follow_tail = false;
        state.conversation_scroll.offset = 17;
        state.conversation_layout.anchor = Some(super::ConversationPosition {
            entry: 0,
            part: 0,
            field: 0,
            byte: 3,
        });
        state.timeline.push(TimelineItem {
            label: "real earlier event".into(),
            summary: None,
            call_id: Some(("old-session".into(), 1)),
        });
        state.conversation.tools.insert(
            ("old-session".into(), 1),
            ToolDetail {
                output: Some("old output".into()),
                ..Default::default()
            },
        );
        state.selected_timeline = Some(0);
        state.detail_expanded = true;
        state.context_gauge = Some(super::ContextGauge {
            tokens: 100,
            input_capacity_tokens: 999,
            threshold_tokens: 900,
            source: ContextTokenSource::Estimated,
            phase: ContextGaugePhase::Normal,
        });
        for (profile, selected, session) in [
            ("other", 1, "new-other-session"),
            ("local", 0, "new-local-session"),
        ] {
            state.handle_event_with_preferences(
                Event::Key(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE)),
                &mut preferences,
            );
            state.models.as_mut().unwrap().selected = selected;
            assert!(
                matches!(state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::SwitchModel(name) if name == profile)
            );
            preferences.model_switch_view = Some(Box::new(state));
            let mut fresh = metadata();
            fresh.session_id = session.into();
            fresh.model_identity = profile.into();
            fresh.model_profiles = model_items();
            for item in &mut fresh.model_profiles {
                item.current = item.profile_name == profile;
            }

            state = TuiState::with_preferences(fresh, &mut preferences);
            assert_eq!(state.session_id, session);
            assert_eq!(state.model_identity, profile);
            assert!(state.context_gauge.is_none());
            assert_eq!(state.input.text, "draft\nkeep me");
            assert_eq!(
                state.conversation.last().unwrap(),
                "answer from earlier turn"
            );
            assert_eq!(state.conversation_scroll.offset, 17);
            assert_eq!(
                state.conversation_layout.anchor,
                Some(super::ConversationPosition {
                    entry: 0,
                    part: 0,
                    field: 0,
                    byte: 3
                })
            );
            assert!(!state.conversation_scroll.follow_tail);
            assert_eq!(state.observation_mode, super::ObservationMode::Hidden);
            assert_eq!(
                state.selected_detail().unwrap().output.as_deref(),
                Some("old output")
            );
            assert!(state.detail_expanded);
            assert!(!state.running);
            assert!(state.models.is_none());
            assert!(preferences.model_switch_view.is_none());
        }
        let other_conversation = TuiState::with_preferences(metadata(), &mut preferences);
        assert!(other_conversation.conversation.is_empty());
        assert!(other_conversation.input.text.is_empty());
    }

    #[test]
    fn blank_model_switch_is_view_only_and_fresh_context_is_authoritative() {
        let mut preferences = super::TuiPreferences::default();
        let state = model_state();
        assert!(state.conversation.is_empty());
        preferences.model_switch_view = Some(Box::new(state));
        let mut fresh_metadata = recovered_tool_metadata();
        fresh_metadata.restored_session.as_mut().unwrap().context = Some(RestoredContextState {
            tokens: 40,
            input_capacity_tokens: 250000,
            threshold_tokens: 200000,
            source: ContextTokenSource::Estimated,
        });
        let restored = TuiState::with_preferences(fresh_metadata, &mut preferences);
        assert_eq!(
            restored.context_gauge.map(|g| g.input_capacity_tokens),
            Some(250000)
        );
        assert!(restored.conversation.is_empty());
    }

    #[test]
    fn model_popup_identity_is_readable_at_wide_narrow_and_short_sizes() {
        for (width, height) in [(100, 30), (24, 24), (24, 9)] {
            let mut state = model_state();
            state.open_models();
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut all = String::new();
            for scroll in 0..12 {
                state.models.as_mut().unwrap().detail_scroll = scroll;
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                all.push_str(
                    &terminal
                        .backend()
                        .buffer()
                        .content()
                        .iter()
                        .map(|cell| cell.symbol())
                        .collect::<String>(),
                );
            }
            let identity = state.model_profiles[0]
                .model_identity
                .replace(" / ", "\n")
                .replace(" · ", "\n");
            for line in wrap_conversation(&identity, width.saturating_sub(4).min(88)) {
                assert!(
                    all.contains(&line),
                    "missing identity segment {line:?} at {width}x{height}"
                );
            }
            assert!(all.contains("chat_completions"));
            assert!(state.conversation.is_empty());
        }
    }
    #[test]
    fn session_and_new_slash_commands_are_local_actions() {
        for command in ["/sessions", "/session", "/list", "/resume", "/continue"] {
            let mut state = state();
            state.managed_commands = true;
            state.input = command.to_owned().into();
            assert!(matches!(
                state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                UiAction::OpenSessions
            ));
            assert!(state.conversation.is_empty());
        }
        for command in ["/new", "/clear"] {
            let mut state = state();
            state.managed_commands = true;
            state.has_conversation_history = true;
            state.input = command.to_owned().into();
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
        state.input = "/new".to_owned().into();

        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Submit(question) if question == "/new"
        ));
    }

    #[test]
    fn slash_completion_filters_navigates_and_fills_before_execution() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/s".to_owned().into();

        assert_eq!(
            state
                .slash_suggestions()
                .iter()
                .map(|command| command.name)
                .collect::<Vec<_>>(),
            vec!["/sessions"]
        );
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert_eq!(state.input.text, "/sessions");

        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::OpenSessions
        ));
    }

    #[test]
    fn slash_completion_is_drawn_above_the_input() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/n".to_owned().into();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();

        terminal.draw(|frame| draw(frame, &mut state)).unwrap();

        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(rendered.contains("命"));
        assert!(rendered.contains("/new"));
        assert_eq!(state.slash_suggestions().len(), 1);
    }

    #[test]
    fn slash_menu_resolves_aliases_to_canonical_commands_and_chinese_guidance() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/".to_owned().into();
        assert_eq!(
            state
                .slash_suggestions()
                .iter()
                .map(|command| command.name)
                .collect::<Vec<_>>(),
            vec!["/sessions", "/new", "/models", "/configure"]
        );
        for alias in ["/session", "/list", "/resume", "/continue", "/clear"] {
            state.input = alias.to_owned().into();
            assert_eq!(
                state.slash_suggestions()[0].name,
                if alias == "/clear" {
                    "/new"
                } else {
                    "/sessions"
                }
            );
        }
        state.input = "/r".to_owned().into();
        assert_eq!(state.slash_suggestions()[0].name, "/sessions");
        for width in [24, 40, 80] {
            state.input = "/".to_owned().into();
            state.reset_slash_completion();
            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let rendered = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(rendered.contains("查") && rendered.contains("新"));
            assert!(!rendered.contains("open conversations"));
            assert!(matches!(
                state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                UiAction::Continue
            ));
            assert_eq!(state.input.text, "/sessions");
        }
    }

    #[test]
    fn exact_slash_command_is_the_selected_candidate() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/session".to_owned().into();

        assert_eq!(state.slash_suggestions()[0].name, "/sessions");
    }

    #[test]
    fn session_rename_is_modal_and_preserves_search_on_cancel() {
        let mut state = state();
        state.open_sessions(vec![SessionListItem {
            path: "one.jsonl".into(),
            label: "中文标题".to_owned(),
            detail: String::new(),
            search_text: String::new(),
            available: true,
            current: true,
        }]);
        state.handle_event(Event::Paste("中文".to_owned()));
        state.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(
            state
                .sessions
                .as_ref()
                .unwrap()
                .rename
                .as_ref()
                .unwrap()
                .editor
                .text,
            "中文标题"
        );
        state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        state.handle_key(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE));
        state.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert!(state.models.is_none());
        assert!(!state.sessions.as_ref().unwrap().delete_armed);
        state.handle_key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        state.handle_event(Event::Paste("新\n".to_owned()));
        assert!(
            matches!(state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::RenameConversation {path, title} if path.ends_with("one.jsonl") && title == "新中文标题")
        );
        // Submitting does not discard the editor; an I/O failure can be retried.
        assert!(state.sessions.as_ref().unwrap().rename.is_some());
        render_at(&mut state, 60, 18);
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        let popup = state.sessions.as_ref().unwrap();
        assert!(popup.rename.is_none());
        assert_eq!(popup.query.text, "中文");
        assert_eq!(popup.selected_item().unwrap().label, "中文标题");
    }

    #[test]
    fn session_rename_save_failure_keeps_the_editor_for_retry() {
        let root = std::env::temp_dir().join(format!(
            "rename-ui-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("repository")).unwrap();
        let repository = codebase_agent::RepositoryBinding::new(root.join("repository")).unwrap();
        let catalog = ConversationCatalog::at(root.join("data"), repository).unwrap();
        let store = catalog.create("test").unwrap();
        let path = store.path().to_owned();
        std::fs::create_dir(path.with_extension("title.json")).unwrap();
        let managed = ManagedTuiContext {
            catalog,
            current_path: Some(path.clone()),
            model_management: None,
        };
        let mut state = state();
        refresh_sessions(&mut state, Some(&managed));
        state.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        state
            .sessions
            .as_mut()
            .unwrap()
            .rename
            .as_mut()
            .unwrap()
            .editor = "草稿".to_owned().into();
        rename_session(&mut state, Some(&managed), &path, "草稿");
        assert!(
            state
                .sessions
                .as_ref()
                .unwrap()
                .feedback
                .as_deref()
                .unwrap()
                .contains("标题保存失败")
        );
        assert_eq!(
            state
                .sessions
                .as_ref()
                .unwrap()
                .rename
                .as_ref()
                .unwrap()
                .editor
                .text,
            "草稿"
        );
        std::fs::remove_dir(path.with_extension("title.json")).unwrap();
        rename_session(&mut state, Some(&managed), &path, "草稿");
        assert!(state.sessions.as_ref().unwrap().rename.is_none());
        assert_eq!(
            state
                .sessions
                .as_ref()
                .unwrap()
                .selected_item()
                .unwrap()
                .label,
            "草稿"
        );
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn session_rename_allows_reset_and_refresh_selects_matching_neighbor() {
        let mut state = state();
        let item = |path: &str, label: &str| SessionListItem {
            path: path.into(),
            label: label.to_owned(),
            detail: String::new(),
            search_text: String::new(),
            available: true,
            current: false,
        };
        state.open_sessions(vec![
            item("one.jsonl", "match one"),
            item("two.jsonl", "match two"),
        ]);
        state.handle_event(Event::Paste("match".to_owned()));
        state.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        for _ in 0..9 {
            state.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        }
        assert!(
            matches!(state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::RenameConversation {title, ..} if title.is_empty())
        );
        state.sessions.as_mut().unwrap().rename = None;
        state.refresh_session_items(vec![
            item("one.jsonl", "default"),
            item("two.jsonl", "match two"),
        ]);
        let popup = state.sessions.as_ref().unwrap();
        assert_eq!(popup.query.text, "match");
        assert_eq!(
            popup.selected_item().unwrap().path,
            PathBuf::from("two.jsonl")
        );
    }

    #[test]
    fn session_popup_switches_and_requires_two_delete_keys() {
        let mut state = state();
        state.open_sessions(vec![SessionListItem {
            path: "other.jsonl".into(),
            label: "other".to_owned(),
            detail: String::new(),
            search_text: String::new(),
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
            detail: String::new(),
            search_text: String::new(),
            available: true,
            current: false,
        }]);
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            UiAction::DeleteConversation(path) if path.ends_with("other.jsonl")
        ));
    }

    #[test]
    fn session_popup_refuses_to_delete_the_running_current_thread() {
        let mut state = state();
        state.running = true;
        state.open_sessions(vec![SessionListItem {
            path: "current.jsonl".into(),
            label: "current".to_owned(),
            detail: String::new(),
            search_text: String::new(),
            available: true,
            current: true,
        }]);

        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            UiAction::Continue
        ));
        assert!(
            state
                .sessions
                .as_ref()
                .unwrap()
                .feedback
                .as_deref()
                .unwrap()
                .contains("仍在运行")
        );
    }
    #[test]
    fn empty_new_is_noop_and_delete_confirmation_is_modal() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/new".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(!state.has_conversation_history);
        state.open_sessions(vec![SessionListItem {
            path: "current.jsonl".into(),
            label: "current".into(),
            detail: String::new(),
            search_text: String::new(),
            available: true,
            current: true,
        }]);
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            UiAction::Continue
        ));
        assert!(state.sessions.as_ref().unwrap().delete_armed);
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.sessions.as_ref().unwrap().delete_armed);
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.sessions.is_some());
        assert!(matches!(
            state.handle_key(KeyEvent::new(
                KeyCode::Char('D'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            UiAction::DeleteConversation(_)
        ));
        assert!(!state.sessions.as_ref().unwrap().delete_armed);
        // A failed execution cannot leave a one-key retry armed.
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            UiAction::Continue
        ));
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!state.sessions.as_ref().unwrap().delete_armed);
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(state.sessions.is_none());
    }

    #[test]
    fn session_list_selects_current_and_mouse_selects_visible_row() {
        let mut state = state();
        state.open_sessions(
            (0..3)
                .map(|index| SessionListItem {
                    path: format!("{index}.jsonl").into(),
                    label: index.to_string(),
                    detail: String::new(),
                    search_text: String::new(),
                    available: true,
                    current: index == 1,
                })
                .collect(),
        );
        assert_eq!(state.sessions.as_ref().unwrap().selected, 1);
        render_at(&mut state, 100, 30);
        let area = state.sessions.as_ref().unwrap().area;
        state.handle_event(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: area.x,
            row: area.y + 4,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(state.sessions.as_ref().unwrap().selected, 2);
    }
    #[test]
    fn deleted_row_selects_neighbor_and_failed_refresh_requires_reconfirmation() {
        let mut state = state();
        let rows = || {
            (0..4)
                .map(|index| SessionListItem {
                    path: format!("{index}.jsonl").into(),
                    label: index.to_string(),
                    detail: String::new(),
                    search_text: String::new(),
                    available: true,
                    current: index == 0,
                })
                .collect::<Vec<_>>()
        };
        state.open_sessions(rows());
        state.move_session_selection(1);
        state.move_session_selection(1);
        state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        state.refresh_session_items(rows());
        assert_eq!(state.sessions.as_ref().unwrap().selected, 2);
        assert!(!state.sessions.as_ref().unwrap().delete_armed);
        let mut remaining = rows();
        remaining.remove(2);
        state.refresh_session_items(remaining);
        let popup = state.sessions.as_ref().unwrap();
        assert_eq!(
            popup.items[popup.selected].path,
            std::path::PathBuf::from("3.jsonl")
        );
    }
    #[test]
    fn session_search_edits_text_and_ctrl_d_deletes_only_filtered_identity() {
        let mut state = state();
        state.input = "background".to_owned().into();
        state.open_sessions(vec![
            SessionListItem {
                path: "first.jsonl".into(),
                label: "first".into(),
                detail: String::new(),
                search_text: "other topic".into(),
                available: true,
                current: true,
            },
            SessionListItem {
                path: "second.jsonl".into(),
                label: "你好".into(),
                detail: String::new(),
                search_text: "debug 中文".into(),
                available: true,
                current: false,
            },
        ]);
        state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert_eq!(state.sessions.as_ref().unwrap().query.text, "d");
        assert!(!state.sessions.as_ref().unwrap().delete_armed);
        assert_eq!(
            state
                .sessions
                .as_ref()
                .unwrap()
                .selected_item()
                .unwrap()
                .path,
            std::path::PathBuf::from("second.jsonl")
        );
        state.handle_event(Event::Paste("EBUG".into()));
        assert_eq!(state.sessions.as_ref().unwrap().filtered.len(), 1);
        state.handle_key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        state.handle_key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        assert_eq!(state.sessions.as_ref().unwrap().query.text, "EBUG");
        state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        state.handle_event(Event::Paste("must not change target".into()));
        assert_eq!(state.sessions.as_ref().unwrap().query.text, "EBUG");
        assert!(
            matches!(state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)), UiAction::DeleteConversation(path) if path.ends_with("second.jsonl"))
        );
        assert_eq!(state.input.text, "background");
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(state.sessions.as_ref().unwrap().query.text.is_empty());
        state.handle_event(Event::Paste("没有匹配".into()));
        assert!(state.sessions.as_ref().unwrap().filtered.is_empty());
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            UiAction::Continue
        ));
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(state.sessions.is_some());
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(state.sessions.is_none());
    }

    #[test]
    fn alias_completion_and_direct_submission_share_one_command() {
        let mut state = state();
        state.managed_commands = true;
        state.has_conversation_history = true;
        state.input = "/cl".to_owned().into();
        assert_eq!(state.slash_suggestions()[0].name, "/new");
        assert!(
            state.slash_suggestions()[0]
                .description_for("/cl")
                .contains("/clear")
        );
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert_eq!(state.input.text, "/new");
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::NewConversation
        ));
        state.input = "/clear".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::NewConversation
        ));
    }
    #[test]
    fn deleting_current_keeps_filtered_candidates_over_a_fresh_blank_background() {
        let mut old = state();
        old.begin_turn("old private question".to_owned());
        old.running = false;
        old.input = "old draft".to_owned().into();
        let row = |id: &str, current| SessionListItem {
            path: format!("{id}.jsonl").into(),
            label: format!("会话 {id}"),
            detail: String::new(),
            search_text: "会话".into(),
            available: true,
            current,
        };
        old.open_sessions(vec![row("old", true), row("next", false)]);
        old.handle_event(Event::Paste("会话".to_owned()));
        let mut preferences = super::TuiPreferences::default();
        preferences.session_list_view = Some(super::SavedSessionList::Conversation(Box::new(old)));
        preferences.deleted_current_conversation();
        let mut fresh = metadata();
        fresh.thread_id = "new".to_owned();
        fresh.session_id = "not-started".to_owned();
        fresh.restored_session = None;
        let mut blank = TuiState::with_preferences(fresh, &mut preferences);
        blank.refresh_session_items(vec![row("next", false)]);
        assert!(blank.conversation.is_empty());
        assert!(blank.input.text.is_empty());
        assert!(!blank.has_conversation_history);
        assert_eq!(blank.thread_id, "new");
        assert_eq!(blank.sessions.as_ref().unwrap().query.text, "会话");
        assert_eq!(
            blank
                .sessions
                .as_ref()
                .unwrap()
                .selected_item()
                .unwrap()
                .path,
            std::path::PathBuf::from("next.jsonl")
        );
        assert!(
            matches!(blank.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::SwitchConversation(path) if path.ends_with("next.jsonl"))
        );
        assert!(blank.conversation.is_empty());
        // Closing the list clears the query first, then exposes the blank composer.
        blank.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(blank.sessions.is_some());
        blank.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(blank.sessions.is_none());
        assert!(blank.conversation.is_empty());
    }

    #[test]
    fn deleting_last_candidate_keeps_empty_list_and_query() {
        let mut state = state();
        state.open_sessions(vec![SessionListItem {
            path: "last.jsonl".into(),
            label: "last".into(),
            detail: String::new(),
            search_text: "last".into(),
            available: true,
            current: true,
        }]);
        state.handle_event(Event::Paste("last".to_owned()));
        state.refresh_session_items(Vec::new());
        let popup = state.sessions.as_ref().unwrap();
        assert!(popup.filtered.is_empty());
        assert_eq!(popup.query.text, "last");
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            UiAction::Continue
        ));
    }
    #[test]
    fn scoped_feedback_unknown_command_keeps_draft_and_clears_on_edit() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/not-a-command".to_owned().into();
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(state.input.text, "/not-a-command");
        assert!(rendered_activity(&mut state, 100).contains("未知命令"));
        assert!(
            super::composer_feedback_lines(&state, 100)
                .join("")
                .contains("/not-a-command")
        );
        state.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert!(state.input_feedback.is_none());
    }

    #[test]
    fn scoped_feedback_session_failure_survives_refresh_and_is_local() {
        let mut state = state();
        state.open_sessions(Vec::new());
        let mut preferences = super::TuiPreferences::default();
        preferences.session_list_view =
            Some(super::SavedSessionList::Conversation(Box::new(state)));
        preferences.session_operation_failed("删除失败：请稍后重试".into());
        let mut restored = TuiState::with_preferences(metadata(), &mut preferences);
        restored.refresh_session_items(Vec::new());
        assert!(rendered_activity(&mut restored, 100).contains("删除失败"));
        assert!(restored.input_feedback.is_none());
        restored.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(restored.sessions.is_none());
    }

    #[test]
    fn scoped_feedback_failed_recovery_does_not_restore_old_conversation() {
        let mut state = state();
        state
            .conversation
            .push("old conversation must not reappear".to_owned());
        state.input = "keep draft".to_owned().into();
        state.open_sessions(Vec::new());
        let mut preferences = super::TuiPreferences::default();
        preferences.session_list_view =
            Some(super::SavedSessionList::Conversation(Box::new(state)));
        preferences.session_operation_failed("删除失败；当前会话恢复失败".into());
        let mut fresh = metadata();
        fresh.thread_id = "unrecovered".into();
        fresh.session_id = "not-started".into();
        let restored = TuiState::with_preferences(fresh, &mut preferences);
        assert!(restored.conversation.is_empty());
        assert_eq!(restored.input.text, "keep draft");
        assert_eq!(restored.thread_id, "unrecovered");
        assert!(
            restored
                .sessions
                .unwrap()
                .feedback
                .unwrap()
                .contains("恢复失败")
        );
    }

    #[test]
    fn scoped_feedback_configuration_conditions_are_not_mutually_exclusive() {
        let mut view = modal_view();
        view.file_error = Some("invalid file".into());
        view.memory_notice = Some("memory unavailable".into());
        view.restart_required = true;
        let text = super::model_management::configuration_details(&view).unwrap();
        assert!(text.contains("invalid file"));
        assert!(text.contains("memory unavailable"));
        assert!(text.contains("重启后生效"));
    }

    #[test]
    fn scoped_feedback_busy_model_rejection_does_not_open_a_modal() {
        let mut state = model_state();
        state.begin_turn("question".into());
        state.handle_key(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE));
        assert!(state.models.is_none());
        assert!(state.management.is_none());
        assert!(state.model_access_notice.is_some());
        assert!(rendered_activity(&mut state, 100).contains("运行中无法切换模型"));
        state.finish_turn(Err(codebase_agent::TurnError::Cancelled));
        assert!(state.model_access_notice.is_none());
    }
    #[test]
    fn scoped_feedback_successful_model_switch_clears_rejected_submission_but_keeps_draft() {
        let mut state = model_state();
        state.input = "retry this question".to_owned().into();
        let question = match state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)) {
            UiAction::Submit(question) => question,
            _ => panic!("question must be offered for admission"),
        };
        let mut preferences = super::TuiPreferences::default();
        preferences.model_switch_view = Some(Box::new(state));
        preferences.submission_failed(question, "missing credentials".to_owned());
        let mut fresh = metadata();
        fresh.model_profiles = model_items();
        let mut rejected = TuiState::with_preferences(fresh, &mut preferences);
        assert!(
            super::composer_feedback_text(&rejected)
                .unwrap()
                .contains("missing credentials")
        );
        rejected.open_models();
        rejected.models.as_mut().unwrap().selected = 1;
        assert!(matches!(
            rejected.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::SwitchModel(_)
        ));
        preferences.model_switch_view = Some(Box::new(rejected));
        let mut selected = metadata();
        selected.model_identity = "replacement model".into();
        let restored = TuiState::with_preferences(selected, &mut preferences);
        assert_eq!(restored.input.text, "retry this question");
        assert_eq!(restored.model_identity, "replacement model");
        assert!(restored.input_feedback.is_none());
        assert!(!super::metadata_text(&restored).contains("missing credentials"));
    }

    #[test]
    fn scoped_feedback_long_input_error_has_a_visible_and_scrollable_full_text_route() {
        let mut state = state();
        state.observation_mode = super::ObservationMode::Hidden;
        let error = format!("{} FULL-ERROR-END", "long recovery detail ".repeat(50));
        state.input_feedback = Some(super::ComposerFeedback::Submission(error.clone()));
        state.input = "draft remains editable".to_owned().into();
        assert!(rendered_activity(&mut state, 60).contains("F3 查看完整提示"));
        state.handle_key(KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE));
        render_at(&mut state, 60, 30);
        assert!(state.metadata_expanded);
        assert_eq!(state.focus, Focus::Metadata);
        assert!(super::metadata_text(&state).contains(&error));
        state.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        assert!(state.metadata_scroll.offset() > 0);
        assert_eq!(state.input.text, "draft remains editable");
    }

    #[test]
    fn scoped_feedback_model_footer_has_no_left_text_even_after_failure() {
        let mut state = state();
        state.activity.phase = super::RunPhase::Failed;
        state.model_presentation = Some(crate::app_config::ModelPresentation {
            name: "current-model".into(),
            reasoning: codebase_agent::ReasoningPolicy::Off,
        });
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let row = state.input_region.y - 1;
        let buffer = terminal.backend().buffer();
        assert!((0..50).all(|x| buffer[(x, row)].symbol() == " "));
        assert!(
            (50..100)
                .filter(|&x| buffer[(x, row)].symbol() != " ")
                .all(|x| buffer[(x, row)].fg == super::theme::MUTED)
        );
        assert!(super::metadata_text(&state).starts_with("运行状态: 本轮失败"));
        state.input_feedback = Some(super::ComposerFeedback::UnknownCommand("/bad".into()));
        assert!(super::metadata_text(&state).starts_with("运行状态: 本轮失败"));
    }

    #[test]
    fn scoped_feedback_configuration_details_do_not_turn_into_input_restrictions() {
        let mut state = state();
        state.configuration_details = Some("配置文件未接受；旧设置保留".into());
        assert!(super::composer_feedback_text(&state).is_none());
        state.input = "still allowed".to_owned().into();
        assert!(
            matches!(state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::Submit(question) if question == "still allowed")
        );
    }

    #[test]
    fn scoped_feedback_session_switch_failure_reopens_list_without_old_content() {
        let mut old = state();
        old.conversation.push("old conversation".to_owned());
        old.open_sessions(vec![SessionListItem {
            path: "target.jsonl".into(),
            label: "target".into(),
            detail: String::new(),
            search_text: String::new(),
            available: true,
            current: false,
        }]);
        let mut preferences = super::TuiPreferences::default();
        preferences.switched_session_popup = old.sessions.take();
        preferences.session_operation_failed("无法恢复目标会话".into());
        let mut restored = TuiState::with_preferences(metadata(), &mut preferences);
        assert!(restored.conversation.is_empty());
        assert!(rendered_activity(&mut restored, 100).contains("无法恢复目标会话"));
        assert_eq!(
            restored
                .sessions
                .as_ref()
                .unwrap()
                .selected_item()
                .unwrap()
                .path,
            PathBuf::from("target.jsonl")
        );
    }

    #[test]
    fn scoped_feedback_session_listing_failure_keeps_operation_warning_readable() {
        let mut state = state();
        state.open_sessions(Vec::new());
        let popup = state.sessions.as_mut().unwrap();
        popup.feedback = Some("会话已删除，但标题元数据清理失败".into());
        popup.list_error = Some("会话列表读取失败；Ctrl+L 重试".into());
        let text = rendered_activity(&mut state, 100);
        assert!(text.contains("标题元数据清理失败"));
        assert!(text.contains("会话列表读取失败"));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL)),
            UiAction::OpenSessions
        ));
    }
}
