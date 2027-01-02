mod hooks;
mod verification;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use clew::application_settings::{LanguageSelection, LanguageSource, SharedLanguage};
use clew::i18n::{LocaleSnapshot, Text, messages};
use clew::mcp::McpRuntimeStatus;
use clew::usage::{UsageSample, UsageSnapshot, billed_input_tokens};
#[cfg(test)]
use clew::{Agent, RunObserver};
use clew::{
    CompactionOutcome, Compactor, ContextTokenSource, ConversationCatalog, Model,
    RestoredConversationEntry, RestoredSessionView, RunObservation, TaskKind, ThreadRecoveryEvent,
    ToolExecutor, TraceEvent, TurnCancellation, TurnError,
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
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use futures::{FutureExt, Stream, StreamExt};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Padding, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod clipboard;
mod copy_text;
mod input_editor;
mod paste_burst;
use paste_burst::{CharDecision, FlushResult, PasteBurst};
mod selection;
use input_editor::{InputEditor, InputRow};
mod cursor_backend;
#[cfg(test)]
mod presentation_regression_tests;
use cursor_backend::CursorBackend;

mod theme {
    use ratatui::style::Color;
    // Neutral dark base matches the observed Windows Terminal default gutter.
    pub const BACKGROUND: Color = Color::Rgb(12, 12, 12);
    pub const PANEL: Color = Color::Rgb(18, 20, 23);
    pub const COMPOSER: Color = Color::Rgb(22, 25, 29);
    pub const USER_MESSAGE: Color = Color::Rgb(23, 30, 37);
    pub const LINE: Color = Color::Rgb(35, 39, 44);
    pub const TEXT: Color = Color::Rgb(214, 223, 231);
    pub const MUTED: Color = Color::Rgb(126, 139, 153);
    pub const ACCENT: Color = Color::Rgb(131, 212, 237);
    pub const SUCCESS: Color = Color::Rgb(149, 216, 186);
    pub const WARNING: Color = Color::Rgb(227, 198, 134);
    pub const ERROR: Color = Color::Rgb(238, 159, 159);
    pub const SELECTION: Color = Color::Rgb(70, 82, 94);
    pub const SELECTED: Color = Color::Rgb(27, 43, 53);
}

mod activity;
mod collaboration;
use crate::subagent_tools::view::CollaborationView;
#[cfg(test)]
mod activity_tests;
mod config_files;
mod conversation;
mod edit_input;
mod elapsed;
mod patch_details;
mod permission_approval;
mod policy_panel;
mod text_animation;
use activity::{ActivityGroup, ActivityNode, GroupOutcome, RunActivity, RunPhase, ToolStatus};
mod fork_picker;
mod markdown;
mod mcp_panel;
mod memory_panel;
mod modal;
mod model_management;
mod model_selector;
mod pending_inputs;
mod provider_configuration;
mod rewind_picker;
mod session_picker;
mod settings_panel;
mod siwc_configuration;
mod worktree_panel;
use session_picker::{SessionAction, SessionPopup};
mod display_messages;
pub(crate) mod file_popup;
mod file_search_interaction;
mod rendering;
mod skill_popup;
mod skills_interaction;
mod window_title;
use display_messages::LocalNotice;
mod steering;
use rendering::*;
#[cfg(test)]
mod steering_integration_tests;
#[cfg(test)]
mod steering_tests;
#[cfg(test)]
mod timeline_segment_tests;
use conversation::{ContentFormat, Conversation, DeliveryState, DisplayMessage};

#[cfg(test)]
mod content_tests;
#[cfg(test)]
mod layout_cache_tests;
#[cfg(test)]
mod performance_tests;
#[cfg(test)]
use crate::application_host::content_channel::{self, observation_channel};
use crate::application_host::{ApprovalPort, EscapePort, SessionPort, TurnCompletion, TurnRequest};

struct EventReader {
    events: UnboundedReceiver<io::Result<Event>>,
    task: tokio::task::JoinHandle<()>,
    accepted: Arc<tokio::sync::Notify>,
    cancel_on_escape: Arc<std::sync::atomic::AtomicBool>,
}

impl EventReader {
    fn new(control: EscapePort) -> Self {
        Self::from_source(EventStream::new(), control)
    }

    #[cfg(test)]
    fn from_stream<S>(source: S, active_cancellation: Arc<Mutex<Option<TurnCancellation>>>) -> Self
    where
        S: Stream<Item = io::Result<Event>> + Unpin + Send + 'static,
    {
        Self::from_source(source, EscapePort::new(active_cancellation, None))
    }

    #[cfg(test)]
    fn from_stream_with_approvals<S>(
        source: S,
        active_cancellation: Arc<Mutex<Option<TurnCancellation>>>,
        approvals: Option<clew::approvals::ApprovalBroker>,
    ) -> Self
    where
        S: Stream<Item = io::Result<Event>> + Unpin + Send + 'static,
    {
        Self::from_source(
            source,
            EscapePort::new(active_cancellation, approvals.map(Into::into)),
        )
    }

    fn from_source<S>(mut source: S, control: EscapePort) -> Self
    where
        S: Stream<Item = io::Result<Event>> + Unpin + Send + 'static,
    {
        let (sender, events) = unbounded();
        let accepted = Arc::new(tokio::sync::Notify::new());
        let cancel_on_escape = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let acknowledgement = accepted.clone();
        let cancel_route = cancel_on_escape.clone();
        let task = tokio::spawn(async move {
            while let Some(event) = source.next().await {
                if let Ok(Event::Key(key)) = &event
                    && is_cancel_key(*key)
                    && cancel_route.load(std::sync::atomic::Ordering::Acquire)
                {
                    control.interrupt_if_no_ask();
                }
                if sender.unbounded_send(event).is_err() {
                    break;
                }
                // Preserve event order across foreground changes (e.g. /settings, Esc).
                // The next Escape may bypass a busy UI only after that UI has
                // accepted the preceding event and published its cancel route.
                acknowledgement.notified().await;
            }
        });
        Self {
            events,
            task,
            accepted,
            cancel_on_escape,
        }
    }
    fn acknowledge(&self, cancel_on_escape: bool) {
        self.update_cancel_route(cancel_on_escape);
        self.accepted.notify_one();
    }

    fn update_cancel_route(&self, cancel_on_escape: bool) {
        self.cancel_on_escape
            .store(cancel_on_escape, std::sync::atomic::Ordering::Release);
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
    pub unavailable_reason: Option<Text>,
}

pub struct TuiMetadata {
    pub(crate) access_context: crate::access_diagnostics::AccessContext,
    pub thread_id: String,
    pub session_id: String,
    pub repository_root: String,
    pub model_presentation: Option<crate::app_config::ModelPresentation>,
    pub model_profiles: Vec<ModelListItem>,
    pub user_images_supported: Option<bool>,
    pub restored_session: Option<RestoredSessionView>,
    pub recovery_events: Vec<ThreadRecoveryEvent>,
    pub instruction_notice: Option<Text>,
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
    pub(crate) policy_store: Option<clew::execpolicy::PolicyStore>,
    pub(crate) collaboration: Option<CollaborationView>,
    pub catalog: ConversationCatalog,
    pub current_path: Option<PathBuf>,
    pub model_management: Option<Arc<Mutex<crate::model_management::ModelManagement>>>,
}

#[derive(Default)]
pub struct TuiPreferences {
    /// Explicit choices for new conversations in this run, never restored from a Thread.
    runtime_permission_mode: Arc<Mutex<Option<clew::approvals::ApprovalMode>>>,
    file_search: Option<(
        clew::file_search::FileSearchSource,
        clew::ToolExecutionRuntime,
    )>,
    workspace_skills: Option<(clew::skills::SkillsSession, clew::ToolExecutionRuntime)>,
    model_switch_view: Option<Box<TuiState>>,
    session_list_view: Option<SavedSessionList>,
    submission_error: Option<Text>,
    model_selection_error: Option<Text>,
    session_feedback: Option<Text>,
    switched_session_popup: Option<SessionPopup>,
    selection_failure: Option<(
        crate::model_management::ModelChoice,
        crate::model_runtime::ModelSelectionError,
    )>,
}

enum SavedSessionList {
    Conversation(Box<TuiState>),
    Blank(Box<SessionPopup>),
}

impl TuiPreferences {
    pub fn initial_permission_mode(&self) -> Option<clew::approvals::ApprovalMode> {
        self.model_switch_view
            .as_ref()
            .and_then(|state| state.permission_initial_override)
            .or_else(|| *self.runtime_permission_mode.lock().unwrap())
    }
    pub fn set_file_search(
        &mut self,
        source: Option<clew::file_search::FileSearchSource>,
        runtime: clew::ToolExecutionRuntime,
    ) {
        self.file_search = source.map(|source| (source, runtime));
    }
    pub fn workspace_skills_failed(&mut self, error: Text) {
        self.submission_error = Some(error);
    }
    pub fn set_workspace_skills(
        &mut self,
        session: Option<clew::skills::SkillsSession>,
        runtime: clew::ToolExecutionRuntime,
    ) {
        self.workspace_skills = session.map(|session| (session, runtime));
    }
    pub fn submission_failed(&mut self, question: String, error: Text) {
        if let Some(state) = self
            .model_switch_view
            .as_mut()
            .filter(|state| state.delivery.pending_inputs.starting())
        {
            state.fail_start_submission(&error);
        } else {
            self.restore_draft(question);
        }
        self.submission_error = Some(error);
    }
    pub fn model_selection_failed(&mut self, error: Text) {
        self.model_selection_error = Some(error);
    }

    pub fn session_operation_failed(&mut self, message: Text) {
        self.session_feedback = Some(message);
    }
    pub fn session_operation_finished(&mut self, warning: Option<Text>) {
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
            SavedSessionList::Conversation(mut state) => state
                .sessions
                .take()
                .map(Box::new)
                .map(SavedSessionList::Blank),
            SavedSessionList::Blank(popup) => Some(SavedSessionList::Blank(popup)),
        });
    }

    pub fn restore_draft(&mut self, question: String) {
        if let Some(state) = self.model_switch_view.as_mut() {
            state.restore_submitted_draft(question);
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SlashCommand {
    name: &'static str,
    aliases: &'static [&'static str],
}
impl SlashCommand {
    fn accepts(&self, input: &str) -> bool {
        self.name == input
            || self.aliases.contains(&input)
            || (self.name == "/hooks" && input.starts_with("/hooks "))
            || (self.name == "/verify" && input.starts_with("/verify "))
    }
    fn matches_prefix(&self, input: &str) -> bool {
        self.name.starts_with(input) || self.aliases.iter().any(|alias| alias.starts_with(input))
    }
    fn description_message(&self) -> clew::i18n::Message {
        match self.name {
            "/sessions" => messages::ui_command_sessions(),
            "/fork" => messages::ui_command_fork(),
            "/edit" => messages::ui_command_edit(),
            "/new" => messages::ui_command_new(),
            "/models" => messages::ui_command_models(),
            "/configure" => messages::ui_command_configure(),
            "/settings" => messages::ui_command_settings(),
            "/language" => messages::ui_command_language(),
            "/skills" => messages::skills_command(),
            "/mcp" => messages::mcp_command(),
            "/memory" => messages::memory_command(),
            "/usage" => messages::ui_command_usage(),
            "/compact" => messages::ui_command_compact(),
            "/agents" => messages::agents_command(),
            "/permissions" => messages::permission_mode_command(),
            "/policy" => messages::policy_command(),
            _ => unreachable!("registered command"),
        }
    }
    fn description_localized(&self, input: &str, locale: &LocaleSnapshot) -> String {
        if self.name == "/verify" {
            return match locale.id() {
                "en" => "Configure delivery verification and inspect evidence",
                "zh-Hant" => "設定交付驗證及查看證據",
                _ => "配置交付验证并查看证据",
            }
            .into();
        }
        if self.name == "/rewind" {
            return "选择回合，预览并恢复代码或对话".into();
        }
        if self.name == "/worktrees" {
            return match locale.id() {
                "en" => "Inspect, merge or clean isolated worktrees",
                _ => "查看、合入或清理隔离工作区",
            }
            .into();
        }
        if self.name == "/hooks" {
            return match locale.id() {
                "en" => "Review, trust, enable or disable lifecycle Hooks",
                "zh-Hant" => "查看、信任及啟停生命週期 Hooks",
                _ => "查看、信任和启停生命周期 Hooks",
            }
            .into();
        }
        if (self.aliases.contains(&input) || !self.name.starts_with(input))
            && let Some(alias) = self.aliases.iter().find(|alias| alias.starts_with(input))
        {
            locale.format(&messages::ui_command_alias(
                *alias,
                self.description_message(),
            ))
        } else {
            locale.format(&self.description_message())
        }
    }
    #[cfg(test)]
    fn description_for(&self, input: &str) -> String {
        self.description_localized(input, &LocaleSnapshot::new("zh-Hans").unwrap())
    }
}
const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        name: "/rewind",
        aliases: &[],
    },
    SlashCommand {
        name: "/worktrees",
        aliases: &[],
    },
    SlashCommand {
        name: "/agents",
        aliases: &[],
    },
    SlashCommand {
        name: "/sessions",
        aliases: &["/session", "/list", "/resume", "/continue"],
    },
    SlashCommand {
        name: "/fork",
        aliases: &[],
    },
    SlashCommand {
        name: "/edit",
        aliases: &[],
    },
    SlashCommand {
        name: "/new",
        aliases: &["/clear"],
    },
    SlashCommand {
        name: "/models",
        aliases: &["/model"],
    },
    SlashCommand {
        name: "/configure",
        aliases: &[],
    },
    SlashCommand {
        name: "/settings",
        aliases: &[],
    },
    SlashCommand {
        name: "/language",
        aliases: &[],
    },
    SlashCommand {
        name: "/skills",
        aliases: &[],
    },
    SlashCommand {
        name: "/mcp",
        aliases: &[],
    },
    SlashCommand {
        name: "/memory",
        aliases: &[],
    },
    SlashCommand {
        name: "/usage",
        aliases: &[],
    },
    SlashCommand {
        name: "/policy",
        aliases: &[],
    },
    SlashCommand {
        name: "/verify",
        aliases: &[],
    },
    SlashCommand {
        name: "/hooks",
        aliases: &[],
    },
    SlashCommand {
        name: "/permissions",
        aliases: &[],
    },
    SlashCommand {
        name: "/compact",
        aliases: &[],
    },
];

/// Only the first slash-prefixed token is a command candidate. A further slash
/// makes it path-like text; a leading space explicitly selects literal input.
/// This is lexical classification, independent of filesystem existence.
fn slash_command_token(input: &str) -> Option<&str> {
    let name = input.strip_prefix('/')?;
    let end = name.find(char::is_whitespace).unwrap_or(name.len());
    let name = &name[..end];
    if name.is_empty() || name.contains('/') {
        return None;
    }
    Some(&input[..end + 1])
}

/// Owns the terminal for the application, independently of individual Agent lifetimes.
pub struct TerminalHost {
    language: Option<SharedLanguage>,
    pub(crate) titles: crate::conversation_title::TitleTasks,
    terminal: TuiTerminal,
    search_cursor: bool,
    window_title: window_title::WindowTitle,
    clipboard: clipboard::ClipboardWorker,
    restored: bool,
}
impl TerminalHost {
    pub fn new(language: SharedLanguage) -> Result<Self, String> {
        let locale = language.lock().unwrap().selection.locale.clone();
        Ok(Self {
            language: Some(language),
            titles: Default::default(),
            terminal: initialize_terminal(&locale)?,
            search_cursor: false,
            window_title: window_title::WindowTitle::new(),
            clipboard: Default::default(),
            restored: false,
        })
    }
    pub async fn run_agent<M, T, C>(
        &mut self,
        mut session: SessionPort<M, T, C>,
        metadata: TuiMetadata,
        managed: Option<ManagedTuiContext>,
        preferences: &mut TuiPreferences,
    ) -> Result<TuiOutcome, String>
    where
        M: Model + Send,
        T: ToolExecutor,
        C: Compactor,
    {
        run_loop(self, &mut session, metadata, managed.as_ref(), preferences).await
    }
    fn locale(&self) -> LocaleSnapshot {
        self.language
            .as_ref()
            .expect("terminal language owner")
            .lock()
            .unwrap()
            .selection
            .locale
            .clone()
    }
    pub async fn run_blank(
        &mut self,
        metadata: TuiMetadata,
        managed: ManagedTuiContext,
        preferences: &mut TuiPreferences,
    ) -> Result<TuiOutcome, String> {
        run_blank_loop(self, metadata, &managed, preferences).await
    }
    pub fn finish<T>(mut self, result: Result<T, String>) -> Result<T, String> {
        self.restored = true;
        {
            let locale = self.locale();
            restore_terminal(&mut self.terminal, result, &locale)
        }
    }
}
impl Drop for TerminalHost {
    fn drop(&mut self) {
        if !self.restored {
            let _ = {
                let locale = self.locale();
                restore_terminal(&mut self.terminal, Ok(()), &locale)
            };
        }
    }
}

async fn run_loop<M, T, C>(
    host: &mut TerminalHost,
    session: &mut SessionPort<M, T, C>,
    mut metadata: TuiMetadata,
    managed: Option<&ManagedTuiContext>,
    preferences: &mut TuiPreferences,
) -> Result<TuiOutcome, String>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    let TerminalHost {
        terminal,
        search_cursor,
        window_title,
        titles,
        clipboard,
        language,
        ..
    } = host;
    let title_eligible = crate::conversation_title::eligible(metadata.restored_session.as_ref());
    let mut initial_question = metadata.initial_question.take();
    let mut state = TuiState::with_preferences(metadata, preferences);
    state.collaboration.bind(
        &state.thread_id,
        managed.and_then(|context| context.collaboration.clone()),
    );
    state.turn_model = titles.turn_model.clone();
    state.user_images_supported = Some(session.supports_user_images());
    state.bind_permissions(session.approvals());
    state.policy_store = managed.and_then(|context| context.policy_store.clone());
    state.skills = session.skills_session();
    state.bind_skill_refresh(session.tool_execution_runtime());
    initialize_language(&mut state, language.as_ref());
    if let Some(permissions) = session.effective_permissions_snapshot() {
        state.notify_local(LocalNotice::Notice(
            messages::session_command_permissions(
                permissions.denied().len() as u64,
                match permissions.network() {
                    clew::permissions::NetworkPermission::Deny => "deny",
                    clew::permissions::NetworkPermission::Allow => "allow",
                },
                permissions.readonly().len() as u64,
                permissions.readwrite().len() as u64,
            )
            .into(),
        ));
    }
    state.delivery.steering_enabled = true;
    state.managed_commands = managed.is_some();
    state.management_available = managed.is_some_and(|context| context.model_management.is_some());
    let fork_read = session.thread_read_handle();
    let command_activity = session.command_activity_handle();
    let collaboration_activity = session.collaboration_activity_handle();
    let mut input = EventReader::new(session.cancel_route());
    let edit_stop = session.cancel_route();
    let mut activity_tick = tokio::time::interval(Duration::from_millis(50));
    activity_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut configuration_tick = tokio::time::interval(Duration::from_millis(750));
    configuration_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    state.refresh_conversation_name(managed);
    fork_picker::show_origin(&mut state, managed);
    refresh_configuration(&mut state, managed, false);
    if state.sessions.is_some() {
        refresh_sessions(&mut state, managed);
    }

    let mut interaction_tick = tokio::time::interval(PasteBurst::recommended_flush_delay());
    interaction_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut redraw = true;
    loop {
        // The SessionPort remains the only durable writer. Draining UI facts
        // does not acknowledge or consume command output for the model.
        let command_generation = command_activity.as_ref().map(|handle| handle.activity());
        let collaboration_generation = collaboration_activity
            .as_ref()
            .map(|inbox| inbox.activity());
        if let Err(error) = session.reconcile_command_activity() {
            state.report_input_feedback(ComposerFeedback::Submission(
                user_error_message(&error, state.access_context).into(),
            ));
        }
        redraw |= drain_ready_observations(&mut state, session.observations(), 128) > 0;
        redraw |= state.sync_permissions();
        input.update_cancel_route(state.escape_cancels_turn());
        redraw |= state.service_clipboard(clipboard);
        redraw |= state.service_file_search();
        redraw |= state.service_skill_refresh();
        redraw |= state.service_collaboration();
        redraw |= fork_picker::service(&mut state);
        redraw |= edit_input::service(&mut state, None);
        if titles.poll() {
            state.refresh_conversation_name(managed);
            if state.sessions.is_some() {
                refresh_sessions(&mut state, managed);
            }
            redraw = true;
        }
        window_title.update(
            &state.repository_root,
            state.conversation_name.as_deref(),
            state.title_activity(),
        );
        if redraw {
            update_search_cursor(terminal, &state, search_cursor);
            draw_terminal(terminal, &mut state)?;
            redraw = false;
        }
        let queued_start = if state.permissions_modal_open()
            || state.mcp_panel.is_some()
            || state.memory_panel.is_some()
            || state.verification_panel.is_some()
            || state.worktree_panel.is_some()
            || state.rewind_panel.is_some()
            || state.edit_query.is_some()
        {
            None
        } else {
            state.next_queued_request()
        };
        let background_ready = state.edit_input.is_none()
            && state.edit_query.is_none()
            && !state.permissions_modal_open()
            && state.mcp_panel.is_none()
            && state.memory_panel.is_none()
            && state.verification_panel.is_none()
            && state.worktree_panel.is_none()
            && state.rewind_panel.is_none()
            && !state.skill_initialization_pending();
        let mut background_request = if !background_ready {
            None
        } else if session.has_command_followup() {
            Some(TurnRequest::CommandCompletion)
        } else if session.has_collaboration_followup() {
            Some(TurnRequest::CollaborationResult)
        } else {
            None
        };
        let action = if let Some(request) = edit_input::take_request(&mut state) {
            UiAction::StartEdit(request)
        } else if let Some(request) = &queued_start {
            match request {
                pending_inputs::QueuedRequest::Input(input) => {
                    UiAction::Submit(input.content().to_owned())
                }
                pending_inputs::QueuedRequest::Compact => UiAction::Compact,
            }
        } else if !state.skill_initialization_pending()
            && state.edit_input.is_none()
            && state.edit_query.is_none()
            && !state.permissions_modal_open()
            && state.mcp_panel.is_none()
            && state.memory_panel.is_none()
            && state.verification_panel.is_none()
            && state.worktree_panel.is_none()
            && state.rewind_panel.is_none()
            && let Some(question) = initial_question.take()
        {
            UiAction::Submit(question)
        } else {
            tokio::select! {
                biased;
                event = input.events.next() => {
                    redraw = true;
                    let event = event.ok_or_else(|| state.locale.format(&messages::terminal_closed()))?.map_err(|error| state.locale.format(&messages::terminal_input(error.to_string())))?;
                    let action = state.handle_event(event);
                    input.acknowledge(state.escape_cancels_turn());
                    action
                }
                _ = interaction_tick.tick(), if clipboard.is_pending() || state.selection_autoscroll_active() || state.paste_burst.is_active() => { redraw |= state.flush_paste_burst_if_due(Instant::now()); redraw |= state.service_clipboard(clipboard); redraw |= state.advance_selection_scroll(); input.update_cancel_route(state.escape_cancels_turn()); UiAction::Continue }
                _ = activity_tick.tick(), if edit_input::work_pending(&state) || state.fork_work.is_some() || state.title_activity().is_animated() || state.activity_animation_visible() || state.file_popup.is_open() || state.skills.is_some() || state.approval_broker.is_some() => { redraw |= state.activity_animation_visible() || state.file_popup.is_open(); UiAction::Continue }
                _ = configuration_tick.tick() => { redraw |= refresh_configuration(&mut state, managed, true); UiAction::Continue }
                _ = async { command_activity.as_ref().unwrap().changed(command_generation.unwrap()).await }, if command_activity.is_some() => { UiAction::Continue }
                _ = async { collaboration_activity.as_ref().unwrap().changed(collaboration_generation.unwrap()).await }, if collaboration_activity.is_some() => UiAction::Continue,
                _ = std::future::ready(()), if background_request.is_some() => UiAction::Background(background_request.take().unwrap()),
            }
        };
        let action = settings_action(action, &mut state, language.as_ref(), managed);
        match action {
            UiAction::Verification(_)
            | UiAction::Hooks(_)
            | UiAction::ChangeLanguage(_)
            | UiAction::ReloadLanguage
            | UiAction::ChangeGlobalPermission(_) => {
                unreachable!("local settings action handled")
            }
            UiAction::Continue => {}
            UiAction::Skills(command) => {
                state.skills_command(&command, managed);
                state.service_skill_refresh();
                redraw = true;
            }
            UiAction::OpenMemory => state.open_memory(managed),
            UiAction::OpenRewind => rewind_picker::open(&mut state, managed, fork_read.as_ref()),
            UiAction::OpenWorktrees => state.open_worktrees(managed),
            UiAction::OpenMcpCatalog => state.open_mcp_catalog(
                managed,
                Some(session.mcp_published_tools()),
                session.mcp_runtime_view().map(|view| view()),
            ),
            UiAction::Exit => return Ok(TuiOutcome::Exit),
            UiAction::NewConversation => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                return Ok(TuiOutcome::NewConversation);
            }
            UiAction::SwitchConversation(path) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.switched_session_popup = state.sessions.take();
                return Ok(TuiOutcome::SwitchConversation(path));
            }
            UiAction::SwitchModel(profile) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SwitchModel(profile));
            }

            UiAction::SelectModel(choice) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SelectModel(choice));
            }
            UiAction::OpenManagement => open_management(&mut state, managed),
            UiAction::OpenConfiguration => open_configuration(&mut state, managed),
            UiAction::Management(command) => execute_management(&mut state, managed, command),
            UiAction::OpenSessions => refresh_sessions(&mut state, managed),
            UiAction::Fork(request) => {
                if let Some(path) =
                    fork_picker::execute(&mut state, managed, fork_read.as_ref(), request)
                {
                    state.cancel_skill_refresh();
                    state.quiesce_file_search().await;
                    return Ok(TuiOutcome::SwitchConversation(path));
                }
                redraw = true;
            }
            UiAction::RenameConversation { path, title } => {
                rename_session(&mut state, managed, &path, &title)
            }
            UiAction::DeleteConversation(path) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.session_list_view =
                    Some(SavedSessionList::Conversation(Box::new(state)));
                return Ok(TuiOutcome::DeleteConversation(path));
            }
            UiAction::OpenEdit => edit_input::open(&mut state, fork_read.as_ref()),
            UiAction::ConfirmEdit => edit_input::confirm(
                &mut state,
                fork_read.as_ref(),
                None,
                session.supports_user_images(),
            ),
            action @ (UiAction::Submit(_)
            | UiAction::Compact
            | UiAction::StartEdit(_)
            | UiAction::Background(_)) => {
                let (compact, question, edit, background) = match action {
                    UiAction::Compact => (true, String::new(), None, None),
                    UiAction::Submit(question) => (false, question, None, None),
                    UiAction::StartEdit(request) => (false, String::new(), Some(request), None),
                    UiAction::Background(TurnRequest::CollaborationResult) => {
                        let Some(request) = session.claim_collaboration_followup(None) else {
                            continue;
                        };
                        (false, String::new(), None, Some(request))
                    }
                    UiAction::Background(request) => (false, String::new(), None, Some(request)),
                    _ => unreachable!(),
                };
                let background_followup = background.is_some();
                let queued_compact = compact && queued_start.is_some();
                let queued_start = queued_start.and_then(|request| match request {
                    pending_inputs::QueuedRequest::Input(input) => Some(input),
                    pending_inputs::QueuedRequest::Compact => None,
                });
                let existing_input = queued_start
                    .as_ref()
                    .or_else(|| state.delivery.pending_inputs.starting_input());
                let selected = match if compact || edit.is_some() || background_followup {
                    Ok(Vec::new())
                } else if let Some(input) = existing_input {
                    state.skills.as_ref().map_or_else(
                        || Ok(input.skills().to_vec()),
                        |session| {
                            session
                                .select_input(&question, input.skills())
                                .map_err(|error| {
                                    Text::from(messages::skills_error(error.to_string()))
                                })
                        },
                    )
                } else {
                    state.preflight_skills(&question, &[])
                } {
                    Ok(selected) => selected,
                    Err(error) => {
                        if state.delivery.pending_inputs.starting() {
                            state.fail_start_submission(error.clone());
                        } else if let Some(input) = queued_start.as_ref() {
                            state
                                .delivery
                                .pending_inputs
                                .register_pending(input.clone(), 0);
                            state
                                .delivery
                                .pending_inputs
                                .reject(input.id(), error.clone());
                        } else {
                            state.restore_submitted_draft(question);
                        }
                        state.report_input_feedback(ComposerFeedback::Submission(error));
                        continue;
                    }
                };
                let title_question =
                    (title_eligible && !compact && edit.is_none() && !background_followup)
                        .then(|| question.clone());
                if !background_followup
                    && let Some(controller) =
                        managed.and_then(|context| context.model_management.as_ref())
                {
                    let mut controller = controller.lock().unwrap();
                    controller.poll();
                    let admission = controller.can_submit();
                    drop(controller);
                    refresh_configuration(&mut state, managed, false);
                    redraw = true;
                    if let Err(error) = admission {
                        if let Some(edit) = edit {
                            edit_input::admission_failed(&mut state, &edit, error);
                            continue;
                        }
                        if compact {
                            if queued_compact {
                                state.delivery.pending_inputs.requeue_compact();
                            }
                            state.delivery.queue_ready = false;
                            state.report_input_feedback(ComposerFeedback::Submission(error));
                            continue;
                        }
                        if state.delivery.pending_inputs.starting() {
                            state.fail_start_submission(&error);
                        } else if let Some(input) = queued_start {
                            state
                                .delivery
                                .pending_inputs
                                .register_pending(input.clone(), 0);
                            state
                                .delivery
                                .pending_inputs
                                .reject(input.id(), error.clone());
                        } else {
                            state.restore_submitted_draft(question);
                        }
                        state.report_input_feedback(ComposerFeedback::Submission(error));
                        continue;
                    }
                }
                let steering_input = if edit.is_none()
                    && !compact
                    && !background_followup
                    && state.delivery.steering_enabled
                {
                    let saved = queued_start
                        .or_else(|| state.delivery.pending_inputs.starting_input().cloned());
                    let input = match saved
                        .map_or_else(|| state.new_submitted_input(question.clone()), Ok)
                    {
                        Ok(input) => input,
                        Err(_) => {
                            state.restore_submitted_draft(question);
                            state.report_input_feedback(ComposerFeedback::Submission(
                                messages::tui_paste_image_limit().into(),
                            ));
                            continue;
                        }
                    };
                    Some(input.with_skills(selected))
                } else {
                    None
                };
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                if edit.is_some() || background_followup {
                    state.begin_task(false);
                } else if compact {
                    state.begin_compaction();
                } else if let Some(input) = &steering_input {
                    state.begin_input_turn(input);
                } else {
                    state.clear_submitted_draft();
                    state.begin_turn(question.clone());
                }
                let request = if let Some(edit) = edit {
                    TurnRequest::Edit(edit)
                } else if let Some(background) = background {
                    background
                } else if compact {
                    TurnRequest::Compact
                } else if let Some(input) = steering_input {
                    TurnRequest::Steered(input)
                } else {
                    TurnRequest::Question(question)
                };
                let edit_identity = match &request {
                    TurnRequest::Edit(edit) => {
                        Some((edit.operation_id.clone(), edit.input_id.clone()))
                    }
                    _ => None,
                };
                let supports_images = session.supports_user_images();
                let (turn, observations, input_handle, cancellation) = session.start(request);
                let mut turn = std::pin::pin!(turn);
                redraw = true;
                loop {
                    redraw |= state.sync_permissions();
                    input.update_cancel_route(state.escape_cancels_turn());
                    // Bound each ready batch so input and completion remain eligible
                    // in the select below; every observation still reaches the timeline.
                    redraw |= drain_ready_observations(&mut state, observations, 128) > 0;
                    redraw |= cancellation.is_cancelled() && !state.activity.cancellation_requested;
                    redraw |= state.service_clipboard(clipboard);
                    redraw |= state.service_file_search();
                    redraw |= state.service_skill_refresh();
                    redraw |= state.service_collaboration();
                    redraw |= fork_picker::service(&mut state);
                    redraw |= edit_input::service(&mut state, Some((&input_handle, &edit_stop)));
                    state.observe_cancellation_state(cancellation.is_cancelled());
                    window_title.update(
                        &state.repository_root,
                        state.conversation_name.as_deref(),
                        state.title_activity(),
                    );
                    // The first running frame and subsequent visible changes share
                    // one request; background polling alone must not reset the cursor.
                    if redraw {
                        update_search_cursor(terminal, &state, search_cursor);
                        draw_terminal(terminal, &mut state)?;
                        redraw = false;
                    }
                    tokio::select! {
                        _ = interaction_tick.tick(), if clipboard.is_pending() || state.selection_autoscroll_active() || state.paste_burst.is_active() => { redraw |= state.flush_paste_burst_if_due(Instant::now()); redraw |= state.service_clipboard(clipboard); redraw |= state.advance_selection_scroll(); input.update_cancel_route(state.escape_cancels_turn()); }
                        _ = activity_tick.tick(), if edit_input::work_pending(&state) || state.fork_work.is_some() || state.title_activity().is_animated() || state.activity_animation_visible() || state.file_popup.is_open() || state.skills.is_some() || state.approval_broker.is_some() => { redraw |= state.activity_animation_visible() || state.file_popup.is_open(); }
                        _ = configuration_tick.tick() => { redraw |= refresh_configuration(&mut state, managed, true); }
                        observation = observations.next() => {
                            if let Some(observation) = observation {
                                state.observe(observation);
                                redraw = true;
                            }
                        }
                        event = input.events.next() => {
                            redraw = true;
                            let event = event
                                .ok_or_else(|| state.locale.format(&messages::terminal_closed()))?
                                .map_err(|error| state.locale.format(&messages::terminal_input(error.to_string())))?;
                            if matches!(&event, Event::Key(key) if is_exit_key(*key)) && !state.has_copy_selection() {
                                return Ok(TuiOutcome::Exit);
                            }
                            if matches!(&event, Event::Key(key) if is_cancel_key(*key)) && state.escape_cancels_turn() {
                                state.observe_cancellation_state(cancellation.is_cancelled());
                            }
                            let action = state.handle_event(event);
                            let action = settings_action(action,&mut state,language.as_ref(),managed);
                            if let UiAction::Skills(command) = &action { state.skills_command(command, managed); }
                            if let UiAction::Fork(request) = &action {
                                fork_picker::execute(&mut state, managed, fork_read.as_ref(), *request);
                            }
                            if matches!(&action, UiAction::OpenEdit) {
                                edit_input::open(&mut state, fork_read.as_ref());
                            }
                            if matches!(&action, UiAction::ConfirmEdit) {
                                edit_input::confirm(&mut state, fork_read.as_ref(), input_handle.active_turn_id(), supports_images);
                            }
                            input.acknowledge(state.escape_cancels_turn());
                            if let UiAction::Submit(content) = action
                                && state.delivery.steering_enabled {
                                state.submit_steer(&input_handle, content);
                            }
                        }
                        result = &mut turn => {
                            while let Some(Some(observation)) = observations.next().now_or_never() {
                                state.observe(observation);
                            }
                            if cancellation.is_cancelled() {
                                state.activity.cancellation_requested = true;
                            }
                            // EventReader signals cancellation before forwarding Esc.
                            // Consume that buffered key while still running, so it cannot
                            // clear a draft restored by finish_turn in the idle loop.
                            let mut confirm_edit_after_finish = false;
                            while let Some(Some(event)) = input.events.next().now_or_never() {
                                let event = event.map_err(|error| state.locale.format(&messages::terminal_input(error.to_string())))?;
                                if matches!(&event, Event::Key(key) if is_exit_key(*key)) && !state.has_copy_selection() {
                                    return Ok(TuiOutcome::Exit);
                                }
                                let action = state.handle_event(event);
                                let action = settings_action(action,&mut state,language.as_ref(),managed);
                                if let UiAction::Skills(command) = &action { state.skills_command(command, managed); }
                                if let UiAction::Fork(request) = &action {
                                    fork_picker::execute(&mut state, managed, fork_read.as_ref(), *request);
                                }
                                if matches!(&action, UiAction::OpenEdit) {
                                    edit_input::open(&mut state, fork_read.as_ref());
                                }
                                confirm_edit_after_finish |= matches!(&action, UiAction::ConfirmEdit);
                                input.acknowledge(state.escape_cancels_turn());
                                if let UiAction::Submit(content) = action
                                    && state.delivery.steering_enabled {
                                    state.submit_steer(&input_handle, content);
                                }
                            }
                            if let Some((operation, input_id)) = &edit_identity {
                                edit_input::finish_unconfirmed(&mut state, operation, input_id);
                            }
                            if let TurnCompletion::Regular(Ok(answer)) = &result
                                && title_eligible
                                && edit_identity.is_none() && !background_followup {
                                if let (Some(context), Some(question)) = (managed, title_question)
                                    && let Some(path) = &context.current_path {
                                    titles.start(context.catalog.clone(), path.clone(), &state.thread_id, &question, answer.content());
                                }
                            }
                            if cancellation.was_hook_aborted() {
                                // Explicitly aborting a Hook confirmation is not
                                // the normal Esc-and-resubmit steer flow.
                                state.delivery.pending_inputs.reject_unrecorded(messages::pending_stopped_unrecorded());
                            }
                            match result {
                                TurnCompletion::Regular(result) => state.finish_turn(result),
                                TurnCompletion::Compact(result) => state.finish_compaction(result),
                            }
                            if confirm_edit_after_finish {
                                edit_input::confirm(&mut state, fork_read.as_ref(), None, supports_images);
                            }
                            refresh_configuration(&mut state, managed, false);
                            redraw = true;
                            break;
                        }
                    }
                }
            }
        }
    }
}

fn initialize_language(state: &mut TuiState, language: Option<&SharedLanguage>) {
    if let Some(language) = language {
        let mut controller = language.lock().unwrap();
        controller.bind_repository(PathBuf::from(&state.repository_root));
        state.use_language(&controller.selection);
    }
}

fn settings_action(
    action: UiAction,
    state: &mut TuiState,
    language: Option<&SharedLanguage>,
    managed: Option<&ManagedTuiContext>,
) -> UiAction {
    if let UiAction::Verification(command) = action {
        verification::manage(state, &command, managed);
        return UiAction::Continue;
    }
    if let UiAction::Hooks(command) = action {
        hooks::manage(state, &command, managed);
        return UiAction::Continue;
    }
    if let UiAction::ChangeGlobalPermission(mode) = action {
        let result = managed
            .and_then(|context| context.model_management.as_ref())
            .ok_or_else(|| messages::permission_mode_unavailable().into())
            .and_then(|controller| controller.lock().unwrap().set_permission_default(mode));
        if result.is_ok() {
            refresh_configuration(state, managed, false);
        }
        if let Some(panel) = state.app_settings.as_mut() {
            panel.permission_saved(mode, result, &state.locale);
        }
        return UiAction::Continue;
    }
    if !matches!(
        action,
        UiAction::ChangeLanguage(_) | UiAction::ReloadLanguage
    ) {
        return action;
    }
    let result = if let Some(language) = language {
        let mut controller = language.lock().unwrap();
        let result = match action {
            UiAction::ChangeLanguage(preference) => controller.apply(&preference),
            _ => controller.reload(),
        };
        if result.is_ok() {
            state.use_language(&controller.selection);
        }
        result
    } else {
        Err(clew::application_settings::SettingsError::Unreadable)
    };
    if let Some(panel) = state.app_settings.as_mut() {
        panel.error = result.err().map(|error| error.message());
    }
    UiAction::Continue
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
    cursor_backend::draw_synchronized(terminal, |frame| draw_with_permissions(frame, state))
        .map_err(|error| {
            state
                .locale
                .format(&messages::terminal_draw(error.to_string()))
        })
}

fn draw_with_permissions(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    draw(frame, state);
    if let Some(panel) = state
        .permission_approval
        .as_mut()
        .filter(|panel| panel.is_open())
    {
        panel.draw(frame, &state.locale);
    } else if let Some(panel) = &mut state.policy_panel {
        panel.draw(frame, &state.locale);
    } else if let Some(panel) = &mut state.permission_modes {
        panel.draw(frame, &state.locale);
    }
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

fn initialize_terminal(locale: &LocaleSnapshot) -> Result<TuiTerminal, String> {
    enable_raw_mode().map_err(|error| locale.format(&messages::terminal_raw(error.to_string())))?;
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, EnterAlternateScreen, EnableMouseCapture) {
        let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        return Err(locale.format(&messages::terminal_enter(error.to_string())));
    }
    // Legacy consoles may lack explicit paste transport. Other failures can happen
    // after the input mode changed: attempt paired cleanup and do not run half-set up.
    if let Err(error) = execute!(stdout, EnableBracketedPaste) {
        let _ = execute!(stdout, DisableBracketedPaste);
        if error.kind() != io::ErrorKind::Unsupported {
            let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
            let _ = disable_raw_mode();
            return Err(locale.format(&messages::terminal_init(error.to_string())));
        }
    }
    Terminal::new(CursorBackend::new(CrosstermBackend::new(stdout))).map_err(|error| {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste);
        let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
        let _ = disable_raw_mode();
        locale.format(&messages::terminal_init(error.to_string()))
    })
}

fn restore_terminal<T>(
    terminal: &mut TuiTerminal,
    result: Result<T, String>,
    locale: &LocaleSnapshot,
) -> Result<T, String> {
    // Cleanup also runs during unwinding, possibly before draw_terminal resets its scope.
    // Hide before releasing a possibly interrupted synchronized frame.
    let _ = terminal.hide_cursor();
    terminal.backend_mut().end_draw();
    let _ = execute!(
        terminal.backend_mut(),
        crossterm::terminal::EndSynchronizedUpdate
    );
    let paste_result = execute!(terminal.backend_mut(), DisableBracketedPaste);
    let _ = execute!(terminal.backend_mut(), SetCursorStyle::DefaultUserShape);
    let screen_result = execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        LeaveAlternateScreen
    );
    let raw_mode_result = disable_raw_mode();
    let cursor_result = terminal.show_cursor();
    result.and_then(|outcome| {
        if let Err(error) = paste_result
            && error.kind() != io::ErrorKind::Unsupported
        {
            return Err(locale.format(&messages::terminal_restore(error.to_string())));
        }
        screen_result
            .map_err(|error| locale.format(&messages::terminal_leave(error.to_string())))?;
        raw_mode_result
            .map_err(|error| locale.format(&messages::terminal_restore(error.to_string())))?;
        cursor_result
            .map_err(|error| locale.format(&messages::terminal_cursor(error.to_string())))?;
        Ok(outcome)
    })
}

async fn run_blank_loop(
    host: &mut TerminalHost,
    metadata: TuiMetadata,
    managed: &ManagedTuiContext,
    preferences: &mut TuiPreferences,
) -> Result<TuiOutcome, String> {
    let TerminalHost {
        terminal,
        search_cursor,
        window_title,
        titles,
        clipboard,
        language,
        ..
    } = host;
    let mut state = blank_state(metadata, preferences, managed);
    initialize_language(&mut state, language.as_ref());
    state.managed_commands = true;
    if managed.current_path.is_none() {
        state.skills = preferences
            .workspace_skills
            .as_ref()
            .map(|(session, _)| session.clone());
        if let Some((_, runtime)) = &preferences.workspace_skills {
            state.bind_skill_refresh(runtime.clone());
        }
    }
    state.management_available = managed.model_management.is_some();
    let mut events = EventStream::new();
    let mut configuration_tick = tokio::time::interval(Duration::from_millis(750));
    configuration_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    state.refresh_conversation_name(Some(managed));
    fork_picker::show_origin(&mut state, Some(managed));
    refresh_configuration(&mut state, Some(managed), false);
    if state.sessions.is_some() {
        refresh_sessions(&mut state, Some(managed));
    }
    let mut interaction_tick = tokio::time::interval(PasteBurst::recommended_flush_delay());
    interaction_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut activity_tick = tokio::time::interval(Duration::from_millis(50));
    activity_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut redraw = true;
    loop {
        redraw |= state.service_clipboard(clipboard);
        redraw |= state.service_file_search();
        redraw |= state.service_skill_refresh();
        redraw |= state.service_collaboration();
        redraw |= fork_picker::service(&mut state);
        if titles.poll() {
            state.refresh_conversation_name(Some(managed));
            if state.sessions.is_some() {
                refresh_sessions(&mut state, Some(managed));
            }
            redraw = true;
        }
        window_title.update(
            &state.repository_root,
            state.conversation_name.as_deref(),
            state.title_activity(),
        );
        if redraw {
            update_search_cursor(terminal, &state, search_cursor);
            draw_terminal(terminal, &mut state)?;
        }
        let event = tokio::select! {
            event = events.next() => event.ok_or_else(|| state.locale.format(&messages::terminal_closed()))?.map_err(|error| state.locale.format(&messages::terminal_input(error.to_string())))?,
            _ = interaction_tick.tick(), if clipboard.is_pending() || state.selection_autoscroll_active() || state.paste_burst.is_active() => { redraw |= state.flush_paste_burst_if_due(Instant::now()); redraw |= state.service_clipboard(clipboard); redraw |= state.advance_selection_scroll(); continue; }
            _ = activity_tick.tick(), if state.fork_work.is_some() || state.title_activity().is_animated() || state.activity_animation_visible() || state.file_popup.is_open() || state.skills.is_some() => { redraw |= state.activity_animation_visible() || state.file_popup.is_open(); continue; }
            _ = configuration_tick.tick() => { redraw = refresh_configuration(&mut state, Some(managed), true); continue; }
        };
        redraw = true;
        let action = state.handle_event(event);
        let action = settings_action(action, &mut state, language.as_ref(), Some(managed));
        match action {
            UiAction::Verification(_)
            | UiAction::Hooks(_)
            | UiAction::ChangeLanguage(_)
            | UiAction::ReloadLanguage
            | UiAction::ChangeGlobalPermission(_) => {
                unreachable!("local settings action handled")
            }
            UiAction::Continue => {}
            UiAction::Skills(command) => {
                state.skills_command(&command, Some(managed));
                state.service_skill_refresh();
            }
            UiAction::OpenMemory => state.open_memory(Some(managed)),
            UiAction::OpenRewind => rewind_picker::open(&mut state, Some(managed), None),
            UiAction::OpenWorktrees => state.open_worktrees(Some(managed)),
            UiAction::OpenMcpCatalog => state.open_mcp_catalog(Some(managed), None, None),
            UiAction::NewConversation => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                return Ok(TuiOutcome::NewConversation);
            }
            UiAction::Exit => return Ok(TuiOutcome::Exit),
            UiAction::Compact => {
                state.notify_local(LocalNotice::Notice(messages::ui_compact_empty().into()));
            }
            UiAction::Submit(question) => {
                let selections = match state.preflight_skills(&question, &[]) {
                    Ok(selections) => selections,
                    Err(error) => {
                        state.restore_submitted_draft(question);
                        state.report_input_feedback(ComposerFeedback::Submission(error));
                        continue;
                    }
                };
                if let Some(controller) = managed.model_management.as_ref() {
                    let mut controller = controller.lock().unwrap();
                    controller.poll();
                    let admission = controller.can_submit();
                    drop(controller);
                    refresh_configuration(&mut state, Some(managed), false);
                    if let Err(error) = admission {
                        state.restore_submitted_draft(question);
                        state.report_input_feedback(ComposerFeedback::Submission(error));
                        continue;
                    }
                }
                state.delivery.steering_enabled = true;
                let Ok(input) = state.new_submitted_input(question.clone()) else {
                    state.restore_submitted_draft(question);
                    state.report_input_feedback(ComposerFeedback::Submission(
                        messages::tui_paste_image_limit().into(),
                    ));
                    continue;
                };
                let input = input.with_skills(selections);
                state.begin_input_turn(&input);
                window_title.update(
                    &state.repository_root,
                    state.conversation_name.as_deref(),
                    state.title_activity(),
                );
                draw_terminal(terminal, &mut state)?;
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::StartConversation(question));
            }
            UiAction::SwitchConversation(path) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.switched_session_popup = state.sessions.take();
                return Ok(TuiOutcome::SwitchConversation(path));
            }
            UiAction::SwitchModel(profile) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SwitchModel(profile));
            }

            UiAction::SelectModel(choice) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.model_switch_view = Some(Box::new(state));
                return Ok(TuiOutcome::SelectModel(choice));
            }
            UiAction::OpenManagement => open_management(&mut state, Some(managed)),
            UiAction::OpenConfiguration => open_configuration(&mut state, Some(managed)),
            UiAction::Management(command) => execute_management(&mut state, Some(managed), command),
            UiAction::OpenSessions => refresh_sessions(&mut state, Some(managed)),
            UiAction::OpenEdit => edit_input::no_source(&mut state),
            UiAction::ConfirmEdit | UiAction::StartEdit(_) | UiAction::Background(_) => {}
            UiAction::Fork(request) => {
                if let Some(path) = fork_picker::execute(&mut state, Some(managed), None, request) {
                    state.cancel_skill_refresh();
                    state.quiesce_file_search().await;
                    return Ok(TuiOutcome::SwitchConversation(path));
                }
            }
            UiAction::RenameConversation { path, title } => {
                rename_session(&mut state, Some(managed), &path, &title)
            }
            UiAction::DeleteConversation(path) => {
                state.cancel_skill_refresh();
                state.quiesce_file_search().await;
                preferences.session_list_view =
                    Some(SavedSessionList::Conversation(Box::new(state)));
                return Ok(TuiOutcome::DeleteConversation(path));
            }
        }
    }
}

fn blank_state(
    metadata: TuiMetadata,
    preferences: &mut TuiPreferences,
    managed: &ManagedTuiContext,
) -> TuiState {
    let mut state = TuiState::with_preferences(metadata, preferences);
    state.approval_broker = None;
    state.permission_approval = None;
    state.permission_modes = None;
    state.policy_panel = None;
    state.policy_store = managed.policy_store.clone();
    state.managed_commands = true;
    state.management_available = managed.model_management.is_some();
    refresh_configuration(&mut state, Some(managed), false);
    state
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
        let mut controller = controller.lock().unwrap();
        controller.refresh_stale_catalogs(crate::model_management::CATALOG_REFRESH_TTL);
        state.management = Some(model_management::ManagementState::selection(
            controller.view(),
        ));
        state.models = None;
        state.sessions = None;
    }
}

fn refresh_configuration(
    state: &mut TuiState,
    managed: Option<&ManagedTuiContext>,
    poll: bool,
) -> bool {
    let mut current_changed = false;
    if let Some(model) = &state.turn_model {
        let snapshot = model.snapshot.lock().unwrap();
        current_changed = state.model_presentation.as_ref() != Some(&snapshot.model.presentation());
        state.model_presentation = Some(snapshot.model.presentation());
        state.access_context =
            crate::access_diagnostics::AccessContext::from_model(&snapshot.model);
    }
    let Some(controller) = managed.and_then(|context| context.model_management.as_ref()) else {
        return current_changed;
    };
    let mut controller = controller.lock().unwrap();
    if let Some(model) = &state.turn_model {
        let snapshot = model.snapshot.lock().unwrap();
        controller.publish_current(Some(&snapshot.model), true, None);
    }
    if poll && !controller.poll() && !current_changed {
        return false;
    }
    let view = controller.view();
    state.model_presentation = view.current_presentation.clone();
    state.global_permission_default = view
        .document
        .as_ref()
        .map(|document| document.permissions.mode);
    if state.approval_broker.is_none() {
        state.permission_defaults = view.document.as_ref().map(|document| PermissionDefaults {
            mode: document.permissions.mode,
            auto_available: controller.can_submit().is_ok() && !view.current_invalid,
        });
    }
    state.submission_blocked = controller.can_submit().err().or_else(|| {
        view.session_error
            .as_ref()
            .map(|error| messages::ui_session_not_ready(error).into())
    });
    if let Some(overlay) = state.management.as_mut() {
        overlay.refresh(view);
    }
    true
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
            state.refresh_conversation_name(Some(managed));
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
                popup.feedback = Some(messages::ui_rename_failed(format!("{error:?}")).into());
                popup.feedback_scroll = 0;
            }
        }
    }
}

fn refresh_sessions(state: &mut TuiState, managed: Option<&ManagedTuiContext>) {
    let Some(managed) = managed else {
        state.open_sessions(Vec::new());
        state.sessions.as_mut().unwrap().list_error =
            Some(messages::ui_sessions_unmanaged().into());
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
                        .unwrap_or_default();
                    SessionListItem {
                        path: entry.path().to_path_buf(),
                        search_text: format!("{} {}", title, entry.user_messages().join(" "))
                            .to_lowercase(),
                        label: title,
                        detail: messages::ui_session_detail(
                            label,
                            session_activity_message(entry.modified(), now),
                        )
                        .into(),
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
            state.sessions.as_mut().unwrap().list_error =
                Some(messages::ui_sessions_failed(format!("{error:?}")).into());
        }
    }
}

fn session_activity_message(modified: Option<SystemTime>, now: SystemTime) -> clew::i18n::Message {
    let Some(elapsed) = modified.and_then(|value| now.duration_since(value).ok()) else {
        return messages::ui_time_unknown();
    };
    match elapsed.as_secs() {
        0..60 => messages::ui_time_now(),
        60..3600 => messages::ui_time_minutes(elapsed.as_secs() / 60),
        3600..86400 => messages::ui_time_hours(elapsed.as_secs() / 3600),
        _ => messages::ui_time_days(elapsed.as_secs() / 86400),
    }
}
#[cfg(test)]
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TuiRegions {
    conversation: Rect,
}

impl TuiRegions {
    fn conversation_content(&self) -> Rect {
        Block::default()
            .padding(Padding::new(2, 2, 1, 1))
            .inner(self.conversation)
    }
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
    Background(TurnRequest),
    Skills(String),
    OpenMcpCatalog,
    OpenMemory,
    Verification(String),
    OpenWorktrees,
    Hooks(String),
    ChangeLanguage(String),
    ReloadLanguage,
    ChangeGlobalPermission(clew::approvals::ApprovalMode),
    Submit(String),
    Compact,
    OpenSessions,
    Fork(fork_picker::Request),
    OpenRewind,
    OpenEdit,
    ConfirmEdit,
    StartEdit(clew::EditRequest),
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
    pub detail: Text,
    pub search_text: String,
    pub available: bool,
    pub current: bool,
}

impl SessionListItem {
    fn title(&self, locale: &LocaleSnapshot) -> String {
        if self.label.is_empty() {
            locale.format(&if self.available {
                messages::ui_untitled()
            } else {
                messages::ui_unrecoverable()
            })
        } else {
            self.label.clone()
        }
    }
}

struct ModelPopup {
    selected: usize,
    detail_scroll: u16,
    detail_max_scroll: u16,
    error: Option<Text>,
}

#[derive(Default, Clone)]
struct ToolDetail {
    command_activity: Option<clew::command_activity::CommandActivity>,
    command_state_unknown: bool,
    tool_name: String,
    arguments: Option<String>,
    output: Option<String>,
    approval: Option<clew::approvals::Receipt>,
    is_error: bool,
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

/// Localized inputs for one usage line. `ratio` is the sentinel `"none"` when
/// no percentage should be shown. The ratio denominator is billed input.
fn prefix_change_text(change: clew::usage::PrefixChange) -> Text {
    use clew::usage::PrefixChange;
    match change {
        PrefixChange::Rules => messages::ui_usage_prefix_rules().into(),
        PrefixChange::Tools => messages::ui_usage_prefix_tools().into(),
        PrefixChange::Skills => messages::ui_usage_prefix_skills().into(),
        PrefixChange::ModelProtocol => messages::ui_usage_prefix_model().into(),
        PrefixChange::Checkpoint => messages::ui_usage_prefix_checkpoint().into(),
    }
}

fn usage_ratio(input: u64, cached: Option<u64>, cache_write: Option<u64>) -> Text {
    let Some(cache_read) = cached else {
        return messages::ui_usage_unreported().into();
    };
    let cached_total = cache_read.saturating_add(cache_write.unwrap_or(0));
    if cached_total > input {
        return messages::ui_usage_anomaly().into();
    }
    let billed = billed_input_tokens(input, Some(cache_read), cache_write);
    if billed == 0 {
        return "none".into();
    }
    format!("{:.1}%", cache_read as f64 * 100.0 / billed as f64).into()
}

/// Localized cache-write field. Missing and zero values are omitted.
fn usage_cache_write(cache_write: Option<u64>) -> Text {
    cache_write
        .filter(|tokens| *tokens > 0)
        .map_or_else(|| "none".into(), |tokens| tokens.to_string().into())
}

#[derive(Default)]
struct ConversationLayoutCache {
    animation_rows: Vec<text_animation::SweepRow>,
    copy_document: selection::CopyDocument,
    width: u16,
    lines: Vec<ConversationLine>,
    anchor: Option<ConversationPosition>,
    projected_offset: usize,
    messages: Vec<CachedMessageLayout>,
}

struct CachedMessageLayout {
    id: usize,
    revision: u64,
    /// Start of this message body, excluding its preceding separator.
    start_row: usize,
    /// Exclusive flattened row boundary; invisible entries keep the previous boundary.
    end_row: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ConversationPosition {
    entry: usize,
    part: usize,
    field: u8,
    byte: usize,
}

#[derive(Clone, Copy, Default)]
struct MessageDecoration {
    inset: u16,
    marker: Option<&'static str>,
    background: bool,
}

#[derive(Clone)]
struct ConversationLine {
    copy: copy_text::CopyRow,
    decoration: MessageDecoration,
    /// Presentation identity is independent of original-content byte anchors.
    is_header: bool,
    text: String,
    position: ConversationPosition,
    presentation: MessagePresentation,
    spans: Vec<Span<'static>>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MessagePresentation {
    #[default]
    Plain,
    User,
    Agent,
    Error,
    System,
    LocalNotice,
    LocalError,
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

#[derive(Clone, Copy)]
enum ModelAccessNotice {
    SwitchWhileRunning,
}
impl ModelAccessNotice {
    fn label_localized(self, width: u16, locale: &LocaleSnapshot) -> String {
        let (full, short) = match self {
            Self::SwitchWhileRunning => (
                messages::ui_switch_running(),
                messages::ui_switch_running_short(),
            ),
        };
        let full = locale.format(&full);
        if full.width() <= usize::from(width) {
            full
        } else {
            truncate_columns(&locale.format(&short), width)
        }
    }
    #[cfg(test)]
    fn label(self, width: u16) -> String {
        self.label_localized(width, &LocaleSnapshot::new("zh-Hans").unwrap())
    }
}

enum ComposerFeedback {
    Submission(Text),
    UnknownCommand(String),
    CommandWhileRunning(String),
    ExitWhileRunning,
}

#[derive(Clone, Copy)]
struct PermissionDefaults {
    mode: clew::approvals::ApprovalMode,
    auto_available: bool,
}

struct TuiState {
    collaboration: collaboration::CollaborationUi,
    collaboration_readonly: bool,
    locale: LocaleSnapshot,
    language_preference: String,
    language_source: LanguageSource,
    app_settings: Option<settings_panel::SettingsPanel>,
    mcp_panel: Option<mcp_panel::Panel>,
    verification_panel: Option<verification::Panel>,
    memory_panel: Option<memory_panel::Panel>,
    rewind_panel: Option<rewind_picker::Panel>,
    rewind_escape: Option<Instant>,
    worktree_panel: Option<worktree_panel::Panel>,
    worktree_label: Option<String>,
    approval_broker: Option<ApprovalPort>,
    permission_approval: Option<permission_approval::PermissionApprovalPanel>,
    permission_modes: Option<permission_approval::PermissionModePanel>,
    policy_panel: Option<policy_panel::Panel>,
    policy_store: Option<clew::execpolicy::PolicyStore>,
    permission_defaults: Option<PermissionDefaults>,
    global_permission_default: Option<clew::approvals::ApprovalMode>,
    permission_initial_override: Option<clew::approvals::ApprovalMode>,
    runtime_permission_mode: Arc<Mutex<Option<clew::approvals::ApprovalMode>>>,
    access_context: crate::access_diagnostics::AccessContext,
    activity: RunActivity,
    thread_id: String,
    session_id: String,
    repository_root: String,
    conversation_name: Option<String>,
    model_presentation: Option<crate::app_config::ModelPresentation>,
    turn_model: Option<crate::turn_model::TurnModelState>,
    model_profiles: Vec<ModelListItem>,
    models: Option<ModelPopup>,
    management: Option<model_management::ManagementState>,
    management_available: bool,
    input: InputEditor,
    user_images_supported: Option<bool>,
    edit_input: Option<edit_input::Draft>,
    edit_query: Option<edit_input::Query>,
    paste_burst: PasteBurst,
    pending_notices: Vec<display_messages::PendingMessage>,
    local_operations: display_messages::LocalOperations,
    hook_notice_entry: Option<usize>,
    skills: Option<clew::skills::SkillsSession>,
    skill_refresh: skills_interaction::SkillsRefreshUi,
    // Identity snapshot between clearing the composer and admitting its submission.
    submitted_skill_choices: Vec<clew::skills::SkillSelection>,
    submitted_draft: Option<InputEditor>,
    skill_popup: skill_popup::SkillPopup,
    file_popup: file_popup::FilePopup,
    file_search: file_search_interaction::FileSearchUi,
    skill_management_open: bool,
    skill_management_selection: usize,
    skill_management_feedback: Option<Text>,
    skill_list: Vec<clew::skills::SkillEntry>,
    submission_blocked: Option<Text>,
    model_access_notice: Option<ModelAccessNotice>,
    conversation: Conversation,
    active_answer: Option<usize>,
    process_scope: Option<clew::ContentScope>,
    content_scope: Option<clew::ContentScope>,
    last_content_scope: Option<clew::ContentScope>,
    conversation_layout: ConversationLayoutCache,
    activity_clock: Instant,
    active_group: Option<usize>,
    running: bool,
    conversation_scroll: ScrollViewport,
    regions: TuiRegions,
    sessions: Option<SessionPopup>,
    fork_picker: Option<fork_picker::ForkPopup>,
    fork_origin_shown: bool,
    fork_attempt: Option<(Option<u64>, String)>,
    fork_work: Option<fork_picker::Work>,
    fork_generation: u64,
    has_conversation_history: bool,
    managed_commands: bool,
    slash_selection: usize,
    slash_completion_hidden: bool,
    context_gauge: Option<ContextGauge>,
    usage: UsageSnapshot,
    scroll_drag: Option<ScrollDrag>,
    body_area: Rect,
    conversation_unread: usize,
    latest_region: Rect,
    input_region: Rect,
    input_body: Rect,
    selection: selection::SelectionState,
    selection_snapshot: Option<Box<selection::DisplaySnapshot>>,
    readonly_surfaces: Vec<selection::ReadonlySurface>,
    delivery: steering::InputDelivery,
}

impl TuiState {
    fn title_activity(&self) -> window_title::Activity {
        if self
            .permission_approval
            .as_ref()
            .is_some_and(|panel| panel.is_open())
        {
            window_title::Activity::NeedsAction
        } else if self.running || self.delivery.pending_inputs.starting() {
            window_title::Activity::Working
        } else {
            window_title::Activity::Idle
        }
    }

    fn bind_permissions(&mut self, broker: Option<ApprovalPort>) {
        self.permission_defaults = None;
        self.permission_initial_override = None;
        self.permission_approval = broker
            .clone()
            .map(permission_approval::PermissionApprovalPanel::new);
        self.permission_modes = None;
        self.approval_broker = broker;
        self.sync_permissions();
        if let Some(broker) = &self.approval_broker {
            self.notify_local(LocalNotice::Notice(
                messages::permission_mode_active(permission_approval::mode_label(
                    broker.mode_snapshot().0,
                ))
                .into(),
            ));
        }
    }

    fn selected_permission_mode(&self) -> Option<clew::approvals::ApprovalMode> {
        self.approval_broker
            .as_ref()
            .map(|broker| broker.mode_snapshot().0)
            .or(self.permission_initial_override)
            .or_else(|| *self.runtime_permission_mode.lock().unwrap())
            .or_else(|| self.permission_defaults.map(|defaults| defaults.mode))
    }

    fn permissions_modal_open(&self) -> bool {
        self.policy_panel.is_some()
            || self.permission_modes.is_some()
            || self
                .permission_approval
                .as_ref()
                .is_some_and(|panel| panel.is_open())
    }

    fn sync_permissions(&mut self) -> bool {
        let was_open = self.permissions_modal_open();
        let changed = self
            .permission_approval
            .as_mut()
            .is_some_and(|panel| panel.sync());
        if !was_open && self.permissions_modal_open() {
            self.reset_selection_for_view();
            self.scroll_drag = None;
        }
        self.sync_tool_reviews() || changed
    }

    /// Pending approval is display-only; it is never a ToolStarted fact.
    fn sync_tool_reviews(&mut self) -> bool {
        let Some(id) = self.active_group else {
            return false;
        };
        let Some(group) = self.conversation.group(id) else {
            return false;
        };
        let pending = self
            .approval_broker
            .as_ref()
            .map(|broker| broker.pending())
            .unwrap_or_default();
        let reviewing = |call_id| {
            self.running
                && group.outcome == GroupOutcome::Running
                && group.session_id == self.session_id
                && pending.iter().any(|request| {
                    request.mode == clew::approvals::ApprovalMode::Auto
                        && request.identity.thread_id == self.thread_id
                        && request.identity.session_id == self.session_id
                        && group.turn_id == Some(request.identity.turn)
                        && request.identity.call_id == call_id
                })
        };
        let changes = group
            .nodes
            .iter()
            .filter_map(|node| match &node.content {
                ActivityNode::Tool(tool) => {
                    let next = tool.status == ToolStatus::Queued && reviewing(tool.call_id);
                    (tool.reviewing != next).then_some((tool.call_id, next))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        if changes.is_empty() {
            return false;
        }
        let group = self.conversation.group_mut(id).unwrap();
        for node in &mut group.nodes {
            if let ActivityNode::Tool(tool) = &mut node.content
                && let Some((_, next)) =
                    changes.iter().find(|(call_id, _)| *call_id == tool.call_id)
            {
                tool.reviewing = *next;
            }
        }
        true
    }

    fn handle_permission_key(&mut self, key: KeyEvent) -> bool {
        self.sync_permissions();
        if self
            .permission_approval
            .as_mut()
            .is_some_and(|panel| panel.handle_key(key))
        {
            return true;
        }
        if let Some(panel) = &mut self.policy_panel {
            if panel.handle_key(key) {
                self.policy_panel = None;
            }
            return true;
        }
        let Some(panel) = &mut self.permission_modes else {
            return false;
        };
        match panel.handle_key(key) {
            permission_approval::PermissionModeAction::Continue => {}
            permission_approval::PermissionModeAction::Close => self.permission_modes = None,
            permission_approval::PermissionModeAction::Select(mode) => {
                if let Some(broker) = &self.approval_broker {
                    if let Err(reason) = broker.set_mode(mode) {
                        self.notify_local(LocalNotice::UrgentError(
                            messages::permission_mode_save_failed(reason).into(),
                        ));
                        return true;
                    }
                    self.notify_local(LocalNotice::Notice(
                        messages::permission_mode_active(permission_approval::mode_label(mode))
                            .into(),
                    ));
                } else if self.permission_defaults.is_some() {
                    self.permission_initial_override = Some(mode);
                    self.notify_local(LocalNotice::Notice(
                        messages::permission_mode_initial(permission_approval::mode_label(mode))
                            .into(),
                    ));
                }
                *self.runtime_permission_mode.lock().unwrap() = Some(mode);
                self.notify_local(LocalNotice::Notice(
                    messages::permission_mode_runtime_default(permission_approval::mode_label(
                        mode,
                    ))
                    .into(),
                ));
                self.permission_modes = None;
                self.sync_permissions();
            }
        }
        true
    }

    /// Publish foreground ownership before EventReader accepts the next key.
    /// Synchronize completion here too: a typed '$' must protect a rapid Esc
    /// even when no frame has been drawn between the two input events.
    fn escape_cancels_turn(&mut self) -> bool {
        self.sync_skill_popup();
        self.sync_file_popup();
        self.sync_permissions();
        !self.permissions_modal_open()
            && self.mcp_panel.is_none()
            && self.memory_panel.is_none()
            && self.rewind_panel.is_none()
            && self.verification_panel.is_none()
            && self.worktree_panel.is_none()
            && self.app_settings.is_none()
            && !self.paste_burst.is_active()
            && self.management.is_none()
            && self.models.is_none()
            && self.sessions.is_none()
            && self.fork_picker.is_none()
            && self.edit_input.is_none()
            && !self.edit_query.as_ref().is_some_and(|query| query.visible)
            && !self.collaboration.is_open()
            && !self.skill_management_open
            && !self.skill_popup.is_open()
            && !self.file_popup.is_open()
            && self.slash_suggestions().is_empty()
    }

    fn use_language(&mut self, selection: &LanguageSelection) {
        if self.locale.id() != selection.locale.id()
            || self.locale.revision() != selection.locale.revision()
        {
            self.conversation_layout.width = 0;
        }
        self.locale = selection.locale.clone();
        self.language_preference = selection.preference.clone();
        self.language_source = selection.source;
    }
    fn activity_animation_visible(&self) -> bool {
        let content = self.regions.conversation_content();
        if self.selection_snapshot.is_some()
            || self.collaboration.is_open()
            || self.permissions_modal_open()
            || self.management.is_some()
            || self.models.is_some()
            || self.sessions.is_some()
            || self.fork_picker.is_some()
            || self.app_settings.is_some()
            || self.mcp_panel.is_some()
            || self.memory_panel.is_some()
            || self.rewind_panel.is_some()
            || self.verification_panel.is_some()
            || self.worktree_panel.is_some()
            || self.skill_management_open
            || content.width == 0
            || content.height == 0
        {
            return false;
        }
        self.conversation_layout
            .lines
            .iter()
            .skip(self.conversation_scroll.offset)
            .take(usize::from(content.height))
            .any(|line| {
                (line.position.field == 0
                    && !line.is_header
                    && !line.text.is_empty()
                    && self.local_operations.animated(line.position.entry))
                    || (self.running
                        && self
                            .conversation
                            .is_group_segment(line.position.entry, self.active_group)
                        && self
                            .conversation
                            .group(line.position.entry)
                            .is_some_and(|group| {
                                group.has_animated_line(
                                    line.position,
                                    &self.activity,
                                    self.active_answer.is_some(),
                                )
                            }))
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
            state.access_context = fresh.access_context;
            state.model_presentation = fresh.model_presentation;
            state.model_profiles = fresh.model_profiles;
            state.user_images_supported = fresh.user_images_supported;
            state.context_gauge = fresh.context_gauge;
            state.usage = fresh.usage;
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
                        state.usage = fresh.usage;
                    }
                }
                SavedSessionList::Blank(popup) => state.sessions = Some(*popup),
            }
            if let Some(popup) = &mut state.sessions {
                popup.delete_armed = false;
            }
            state.scroll_drag = None;
        }
        if let Some(error) = preferences.submission_error.take() {
            state.report_input_feedback(ComposerFeedback::Submission(error));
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
            popup.feedback = Some(message.into());
            popup.feedback_scroll = 0;
        }
        state.reset_selection_for_view();
        state.file_search =
            file_search_interaction::FileSearchUi::new(preferences.file_search.clone());
        state.skill_refresh = skills_interaction::SkillsRefreshUi::default();
        state.runtime_permission_mode = preferences.runtime_permission_mode.clone();
        state
    }

    fn new(metadata: TuiMetadata) -> Self {
        let has_conversation_history = metadata
            .restored_session
            .as_ref()
            .is_some_and(|restored| restored.history_entries > 0)
            || metadata.thread_id == "unrecovered";
        let mut conversation = Conversation::default();

        if let Some(restored) = &metadata.restored_session {
            conversation.push_product(
                MessagePresentation::System,
                messages::ui_restored_header(restored.history_entries as u64),
            );
            project_restored_conversation(&mut conversation, &restored.conversation, false);
            conversation.push_product(
                MessagePresentation::System,
                messages::ui_current_session(&metadata.session_id),
            );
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
            collaboration: Default::default(),
            collaboration_readonly: false,
            locale: LocaleSnapshot::new("zh-Hans").expect("test and detached UI default"),
            language_preference: "zh-Hans".into(),
            language_source: LanguageSource::Selection,
            app_settings: None,
            mcp_panel: None,
            verification_panel: None,
            memory_panel: None,
            rewind_panel: None,
            rewind_escape: None,
            worktree_panel: None,
            worktree_label: clew::worktrees::ManagedWorktree::for_path(std::path::Path::new(
                &metadata.repository_root,
            ))
            .ok()
            .flatten()
            .map(|w| format!("⎇ {}", w.branch)),
            approval_broker: None,
            permission_approval: None,
            permission_modes: None,
            policy_panel: None,
            policy_store: None,
            permission_defaults: None,
            global_permission_default: None,
            permission_initial_override: None,
            runtime_permission_mode: Arc::default(),
            activity: RunActivity::default(),
            thread_id: metadata.thread_id,
            session_id: metadata.session_id,
            repository_root: metadata.repository_root,
            conversation_name: None,
            access_context: metadata.access_context,
            model_presentation: metadata.model_presentation,
            turn_model: None,
            model_profiles: metadata.model_profiles,
            models: None,
            management: None,
            management_available: false,
            input: InputEditor::default(),
            user_images_supported: metadata.user_images_supported,
            edit_input: None,
            edit_query: None,
            paste_burst: PasteBurst::default(),
            pending_notices: Vec::new(),
            local_operations: display_messages::LocalOperations::default(),
            hook_notice_entry: None,
            skills: None,
            skill_refresh: skills_interaction::SkillsRefreshUi::default(),
            submitted_skill_choices: Vec::new(),
            submitted_draft: None,
            skill_popup: skill_popup::SkillPopup::default(),
            file_popup: file_popup::FilePopup::default(),
            file_search: file_search_interaction::FileSearchUi::default(),
            skill_management_open: false,
            skill_management_selection: 0,
            skill_management_feedback: None,
            skill_list: Vec::new(),
            submission_blocked: None,
            model_access_notice: None,
            conversation,
            active_answer: None,
            process_scope: None,
            content_scope: None,
            last_content_scope: None,
            conversation_layout: ConversationLayoutCache::default(),
            activity_clock: Instant::now(),
            active_group: None,
            running: false,
            conversation_scroll: ScrollViewport::new_following_tail(),
            regions: TuiRegions::default(),
            sessions: None,
            fork_picker: None,
            fork_origin_shown: false,
            fork_attempt: None,
            fork_work: None,
            fork_generation: 0,
            has_conversation_history,
            managed_commands: false,
            slash_selection: 0,
            slash_completion_hidden: false,
            context_gauge,
            usage: metadata
                .restored_session
                .as_ref()
                .map(|restored| restored.usage.clone())
                .unwrap_or_default(),
            scroll_drag: None,
            body_area: Rect::default(),
            conversation_unread: 0,
            latest_region: Rect::default(),
            input_region: Rect::default(),
            input_body: Rect::default(),
            selection: Default::default(),
            selection_snapshot: None,
            readonly_surfaces: Vec::new(),
            delivery: steering::InputDelivery::default(),
        };
        if let Some(notice) = metadata.instruction_notice {
            state
                .conversation
                .push_product(MessagePresentation::LocalNotice, notice);
        }
        for event in metadata.recovery_events {
            let message = match event {
                ThreadRecoveryEvent::CompatibilityWarning { .. } => {
                    messages::timeline_recovery_compatibility()
                }
                ThreadRecoveryEvent::TailBytesDiscarded { bytes } => {
                    messages::timeline_recovery_tail(bytes as u64)
                }
                ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
                    interrupted_turn_id,
                    call_id,
                    ..
                } => messages::timeline_recovery_call(call_id, interrupted_turn_id),
                ThreadRecoveryEvent::InterruptedRecorded {
                    interrupted_turn_id,
                    ..
                } => messages::timeline_recovery_interrupted(interrupted_turn_id),
            };
            state
                .conversation
                .push_product(MessagePresentation::LocalNotice, message);
        }
        state
    }

    // Local commands are classified before either Steer or Queue captures the draft.
    fn refresh_conversation_name(&mut self, managed: Option<&ManagedTuiContext>) {
        self.conversation_name = managed.and_then(|context| {
            context
                .current_path
                .as_ref()
                .and_then(|path| context.catalog.title(path).ok().flatten())
        });
    }

    #[cfg(test)]
    fn handle_local_command(&mut self) -> Option<UiAction> {
        self.handle_local_command_with_queue(false)
    }

    fn handle_local_command_with_queue(&mut self, queue: bool) -> Option<UiAction> {
        let body = self.input.expanded_text();
        if body.starts_with(' ') || body.contains('\n') {
            return None;
        }
        let question = body.trim().to_owned();
        let exact = SLASH_COMMANDS
            .iter()
            .find(|command| command.accepts(&question));
        if exact.is_none() && !self.slash_completion_hidden {
            let suggestions = self.slash_suggestions();
            if let Some(command) = suggestions.get(self.slash_selection) {
                self.input.clear_for_local_command();
                self.input.insert(command.name);
                self.slash_completion_hidden = true;
                return Some(UiAction::Continue);
            }
        }
        let fork = question == "/fork" || question == "/fork history";
        let name = if fork {
            "/fork"
        } else {
            exact.map_or(question.as_str(), |command| command.name)
        };
        let skills = question == "/skills" || question.starts_with("/skills ");
        let local = skills
            || matches!(
                name,
                "/models"
                    | "/verify"
                    | "/hooks"
                    | "/settings"
                    | "/language"
                    | "/usage"
                    | "/memory"
                    | "/rewind"
                    | "/worktrees"
                    | "/permissions"
                    | "/policy"
                    | "/compact"
                    | "/agents"
                    | "/mcp"
            )
            || self.managed_commands && slash_command_token(&question).is_some();
        if !local {
            return None;
        }
        let known = skills || fork || exact.is_some();
        if !known {
            self.slash_completion_hidden = true;
            self.report_input_feedback(ComposerFeedback::UnknownCommand(
                slash_command_token(&question).unwrap().to_owned(),
            ));
            return Some(UiAction::Continue);
        }
        if self.running && name == "/compact" && queue {
            self.delivery.pending_inputs.enqueue_compact();
            self.input.clear_for_local_command();
            self.clear_submitted_draft();
            self.reset_slash_completion();
            return Some(UiAction::Continue);
        }
        if self.running
            && !skills
            && !matches!(
                name,
                "/settings"
                    | "/verify"
                    | "/hooks"
                    | "/language"
                    | "/usage"
                    | "/memory"
                    | "/rewind"
                    | "/worktrees"
                    | "/permissions"
                    | "/policy"
                    | "/agents"
                    | "/fork"
                    | "/edit"
            )
        {
            self.report_input_feedback(ComposerFeedback::CommandWhileRunning(name.to_owned()));
            return Some(UiAction::Continue);
        }
        let action = if skills {
            UiAction::Skills(question)
        } else {
            match name {
                "/policy" => {
                    self.policy_panel = Some(policy_panel::Panel::new(
                        self.approval_broker.clone(),
                        self.policy_store.clone(),
                    ));
                    self.reset_selection_for_view();
                    UiAction::Continue
                }
                "/permissions" => {
                    if let Some(broker) = &self.approval_broker {
                        self.permission_modes =
                            Some(permission_approval::PermissionModePanel::new(
                                broker.mode_snapshot().0,
                                broker.has_reviewer(),
                            ));
                        self.reset_selection_for_view();
                    } else if let Some(defaults) = self.permission_defaults {
                        self.permission_modes =
                            Some(permission_approval::PermissionModePanel::for_new_session(
                                self.selected_permission_mode().unwrap_or(defaults.mode),
                                defaults.auto_available,
                            ));
                        self.reset_selection_for_view();
                    } else {
                        self.notify_local(LocalNotice::UrgentError(
                            messages::permission_mode_unavailable().into(),
                        ));
                    }
                    UiAction::Continue
                }
                "/settings" | "/language" => {
                    self.app_settings = Some(
                        settings_panel::SettingsPanel::new(
                            name == "/language",
                            &self.language_preference,
                        )
                        .with_permission_default(self.global_permission_default),
                    );
                    UiAction::Continue
                }
                "/agents" => {
                    self.collaboration.open();
                    UiAction::Continue
                }
                "/models" => self.open_models(),
                "/compact" => UiAction::Compact,
                "/configure" => UiAction::OpenConfiguration,
                "/sessions" => UiAction::OpenSessions,
                "/fork" => UiAction::Fork(if question == "/fork history" {
                    fork_picker::Request::History
                } else {
                    fork_picker::Request::Latest
                }),
                "/verify" => UiAction::Verification(question.clone()),
                "/hooks" => UiAction::Hooks(question.clone()),
                "/mcp" => UiAction::OpenMcpCatalog,
                "/memory" => UiAction::OpenMemory,
                "/rewind" => UiAction::OpenRewind,
                "/worktrees" => UiAction::OpenWorktrees,
                "/edit" => UiAction::OpenEdit,
                "/usage" => {
                    let notice = self.usage_notice();
                    self.notify_local(LocalNotice::Notice(notice));
                    UiAction::Continue
                }
                "/new" if self.has_conversation_history => UiAction::NewConversation,
                _ => UiAction::Continue,
            }
        };
        self.input.clear_for_local_command();
        self.clear_submitted_draft();
        self.reset_slash_completion();
        Some(action)
    }

    fn open_mcp_catalog(
        &mut self,
        managed: Option<&ManagedTuiContext>,
        published: Option<Vec<String>>,
        runtime: Option<McpRuntimeStatus>,
    ) {
        let saved = managed.and_then(|context| {
            let config = context.model_management.as_ref()?.lock().ok()?.view().path;
            let store = crate::config_store::ConfigStore::new(
                config,
                Some(context.catalog.repository().root()),
            )
            .ok()?;
            store.ensure_writable().ok()?;
            crate::mcp_management::read(&store).ok()
        });
        self.reset_selection_for_view();
        self.mcp_panel = Some(mcp_panel::Panel::new(saved, published, runtime));
    }

    fn apply_composer_paste(&mut self, text: &str) {
        self.release_reading_selection();
        let locale = &self.locale;
        self.input.insert_paste(text, |lines, chars| {
            locale.format(&messages::tui_paste_summary(chars as u64, lines as u64))
        });
        self.reset_slash_completion();
    }

    fn flush_paste_burst_if_due(&mut self, now: Instant) -> bool {
        match self.paste_burst.flush_if_due(now) {
            FlushResult::Paste(text) => self.apply_composer_paste(&text),
            FlushResult::Typed(ch) => {
                self.input.insert(&ch.to_string());
                self.reset_slash_completion();
            }
            FlushResult::None => return false,
        }
        true
    }

    fn finish_paste_burst(&mut self) {
        if let Some(text) = self.paste_burst.flush_before_modified_input() {
            self.apply_composer_paste(&text);
        }
        self.paste_burst.clear_window_after_non_char();
    }

    // Adapted from Codex ChatComposer's input handling around PasteBurst (59cd242d).
    // Classify before local commands, skill completion, submit, and steering shortcuts.
    fn handle_paste_burst_key(&mut self, key: KeyEvent, now: Instant) -> bool {
        let non_text = key
            .modifiers
            .intersects(KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META)
            || (key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                && !(cfg!(windows)
                    && key
                        .modifiers
                        .contains(KeyModifiers::CONTROL | KeyModifiers::ALT)));
        if !non_text && matches!(key.code, KeyCode::Enter | KeyCode::Tab) {
            let ch = if key.code == KeyCode::Enter {
                '\n'
            } else {
                '\t'
            };
            if self.paste_burst.append_control_char_if_active(ch, now) {
                return true;
            }
            if self.paste_burst.direct_insert_newline_should_insert(now) {
                self.apply_composer_paste(&ch.to_string());
                self.paste_burst.extend_window(now);
                return true;
            }
        }
        if !non_text && let KeyCode::Char(ch) = key.code {
            let decision = if ch.is_ascii() {
                Some(self.paste_burst.on_plain_char(ch, now))
            } else {
                // Non-ASCII/IME commits are visible immediately unless a burst is active.
                if self.paste_burst.try_append_char_if_active(ch, now) {
                    self.paste_burst.on_plain_char_no_hold(now);
                    return true;
                }
                if let Some(text) = self.paste_burst.flush_before_modified_input() {
                    // Preserve a pending ASCII prefix before the IME text.
                    self.apply_composer_paste(&text);
                }
                self.paste_burst.on_plain_char_no_hold(now)
            };
            match decision {
                Some(CharDecision::RetainFirstChar) => return true,
                Some(CharDecision::BufferAppend | CharDecision::BeginBufferFromPending) => {
                    self.paste_burst.append_char_to_buffer(ch, now);
                    return true;
                }
                Some(CharDecision::BeginBuffer { retro_chars }) => {
                    let cursor = self.input.cursor_byte;
                    if let Some(grab) = self.paste_burst.decide_begin_buffer(
                        now,
                        &self.input.text[..cursor],
                        retro_chars as usize,
                    ) {
                        if grab.grabbed.is_empty()
                            || self.input.retract_paste_burst(grab.start_byte)
                        {
                            self.paste_burst.append_char_to_buffer(ch, now);
                            return true;
                        }
                        self.paste_burst.clear_after_explicit_paste();
                    }
                }
                None => {}
            }
            self.input.insert(&ch.to_string());
            self.reset_slash_completion();
            return true;
        }
        self.finish_paste_burst();
        false
    }

    fn handle_key(&mut self, key: KeyEvent) -> UiAction {
        self.handle_key_at(key, Instant::now())
    }

    fn handle_key_at(&mut self, key: KeyEvent, now: Instant) -> UiAction {
        if key.kind != KeyEventKind::Press {
            return UiAction::Continue;
        }
        if !is_exit_key(key)
            && let Some(panel) = &mut self.rewind_panel
        {
            return match panel.key(key) {
                Some(action) => action,
                None => {
                    self.rewind_panel = None;
                    UiAction::Continue
                }
            };
        }
        if key.code != KeyCode::Esc {
            self.rewind_escape = None;
        }
        if !is_exit_key(key) && self.handle_permission_key(key) {
            return UiAction::Continue;
        }
        if !is_exit_key(key)
            && let Some(panel) = &mut self.verification_panel
        {
            if panel.key(key) {
                self.verification_panel = None;
            }
            return UiAction::Continue;
        }
        if !is_exit_key(key)
            && let Some(panel) = &mut self.worktree_panel
        {
            if panel.key(key) {
                self.worktree_panel = None;
            }
            return UiAction::Continue;
        }
        if !is_exit_key(key)
            && let Some(panel) = &mut self.memory_panel
        {
            if panel.key(key) {
                self.memory_panel = None;
            }
            return UiAction::Continue;
        }
        if !is_exit_key(key)
            && let Some(panel) = &mut self.mcp_panel
        {
            if panel.handle_key(key.code) {
                self.mcp_panel = None;
            }
            return UiAction::Continue;
        }
        if !is_exit_key(key)
            && let Some(popup) = &mut self.fork_picker
        {
            return match popup.handle_key(key.code) {
                Some(action) => action,
                None => {
                    self.fork_picker = None;
                    self.fork_generation = self.fork_generation.wrapping_add(1);
                    UiAction::Continue
                }
            };
        }
        if !is_exit_key(key)
            && let Some(query) = &mut self.edit_query
            && query.visible
        {
            if is_cancel_key(key) {
                query.visible = false;
            }
            return UiAction::Continue;
        }
        if !is_exit_key(key)
            && self
                .edit_input
                .as_ref()
                .is_some_and(edit_input::Draft::sending)
        {
            return UiAction::Continue;
        }
        if key.code == KeyCode::Char('g') && key.modifiers == KeyModifiers::CONTROL {
            self.finish_paste_burst();
            self.collaboration.open();
            return UiAction::Continue;
        }
        if self.composer_accepts_paste() {
            self.flush_paste_burst_if_due(now);
            if self.handle_paste_burst_key(key, now) {
                return UiAction::Continue;
            }
        } else {
            self.finish_paste_burst();
        }
        self.scroll_drag = None;
        if self.skill_management_open && !is_exit_key(key) {
            return self
                .handle_skill_popup_key(key)
                .unwrap_or(UiAction::Continue);
        }
        if self.selection_copy_key(key) {
            return UiAction::Continue;
        }
        if is_exit_key(key) {
            return UiAction::Exit;
        }
        if let Some(panel) = &mut self.app_settings {
            return match panel.handle_key(key) {
                Some(action) => action,
                None => {
                    self.app_settings = None;
                    UiAction::Continue
                }
            };
        }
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
        if self.models.is_some() {
            return self.handle_model_key(key);
        }
        if self.sessions.is_some() {
            return self.handle_session_key(key);
        }
        if let Some(action) = self.handle_skill_popup_key(key) {
            return action;
        }
        if let Some(action) = self.handle_file_popup_key(key) {
            return action;
        }
        if key.code == KeyCode::Enter && key.modifiers == KeyModifiers::ALT {
            if self.input.expand_paste_at_cursor() {
                self.reset_slash_completion();
            }
            return UiAction::Continue;
        }
        if let Some(edit) = &self.edit_input {
            match key.code {
                KeyCode::Esc if key.modifiers.is_empty() => {
                    edit_input::Draft::restore_ordinary(self);
                    return UiAction::Continue;
                }
                KeyCode::Enter if key.modifiers.is_empty() => {
                    if self.input.expanded_text().trim().is_empty() && edit.image_count == 0 {
                        self.report_input_feedback(ComposerFeedback::Submission(
                            messages::edit_input_blank().into(),
                        ));
                        return UiAction::Continue;
                    }
                    return UiAction::ConfirmEdit;
                }
                _ => {}
            }
        } else {
            if self.managed_commands
                && key.code == KeyCode::Up
                && key.modifiers == KeyModifiers::ALT
            {
                return UiAction::OpenEdit;
            }
            if (key.code == KeyCode::Enter && !key.modifiers.contains(KeyModifiers::SHIFT)
                || key.code == KeyCode::Tab && key.modifiers.is_empty() && self.running)
                && let Some(action) = self.handle_local_command_with_queue(key.code == KeyCode::Tab)
            {
                return action;
            }
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
            if self.running {
                self.report_input_feedback(ComposerFeedback::ExitWhileRunning);
                return UiAction::Continue;
            }
            return UiAction::Exit;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Home => {
                    self.conversation_layout.anchor = None;
                    self.conversation_scroll.jump_to_start();
                    return UiAction::Continue;
                }
                KeyCode::End => {
                    self.return_to_latest();
                    return UiAction::Continue;
                }
                _ => {}
            }
        }
        {
            match key.code {
                KeyCode::PageUp => {
                    self.conversation_layout.anchor = None;
                    self.conversation_scroll.page_up();
                    return UiAction::Continue;
                }
                KeyCode::PageDown => {
                    self.conversation_layout.anchor = None;
                    self.conversation_scroll.page_down();
                    return UiAction::Continue;
                }
                _ => {}
            }
        }

        if self.composer_is_editable() {
            match key.code {
                KeyCode::Char('u')
                    if self.delivery.steering_enabled
                        && !self.running
                        && self.edit_input.is_none()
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
                KeyCode::Enter | KeyCode::Tab
                    if self.edit_input.is_none()
                        && self.running
                        && self.delivery.steering_enabled
                        && key.modifiers.is_empty() =>
                {
                    let content = self.input.expanded_text();
                    if self.activity.cancellation_requested
                        || (content.trim().is_empty() && !self.input.has_images())
                        || !self.clipboard_images_ready_to_send()
                    {
                        return UiAction::Continue;
                    }
                    let selections = match self.preflight_skills(&content, &[]) {
                        Ok(selections) => selections,
                        Err(error) => {
                            self.report_input_feedback(ComposerFeedback::Submission(error));
                            return UiAction::Continue;
                        }
                    };
                    self.capture_submitted_draft();
                    if key.code == KeyCode::Tab
                        || self.delivery.pending_inputs.starting()
                        || self.delivery.compacting
                    {
                        let Ok(input) = self.new_submitted_input(content.clone()) else {
                            self.restore_submitted_draft(content);
                            self.report_input_feedback(ComposerFeedback::Submission(
                                messages::tui_paste_image_limit().into(),
                            ));
                            return UiAction::Continue;
                        };
                        let input = input.with_skills(selections);
                        self.remember_submitted_input(&input);
                        self.delivery.pending_inputs.enqueue_input(input);
                        UiAction::Continue
                    } else {
                        UiAction::Submit(content)
                    }
                }
                KeyCode::Enter if self.edit_input.is_none() => {
                    let question = self.input.expanded_text();
                    if (question.trim().is_empty() && !self.input.has_images())
                        || !self.clipboard_images_ready_to_send()
                    {
                        UiAction::Continue
                    } else {
                        self.capture_submitted_draft();
                        self.reset_slash_completion();
                        UiAction::Submit(question)
                    }
                }
                KeyCode::Backspace => {
                    self.input.edit_key(
                        KeyCode::Backspace,
                        rendering::input_content_width(self.input_region.width) as usize,
                    );
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                KeyCode::Esc if self.running => UiAction::Continue,
                KeyCode::Esc => {
                    if self.input.text.is_empty() {
                        if self.rewind_escape.take().is_some_and(|at| {
                            now.saturating_duration_since(at) <= Duration::from_millis(500)
                        }) {
                            return UiAction::OpenRewind;
                        }
                        self.rewind_escape = Some(now);
                    }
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
                    self.input.edit_key(
                        key.code,
                        rendering::input_content_width(self.input_region.width) as usize,
                    );
                    self.reset_slash_completion();
                    UiAction::Continue
                }
                _ => UiAction::Continue,
            }
        } else {
            UiAction::Continue
        }
    }

    fn handle_event(&mut self, event: Event) -> UiAction {
        self.sync_permissions();
        if self.permissions_modal_open() {
            return match event {
                Event::Paste(text)
                    if !self
                        .permission_approval
                        .as_ref()
                        .is_some_and(|panel| panel.is_open()) =>
                {
                    if let Some(panel) = &mut self.policy_panel {
                        panel.paste(&text);
                    }
                    UiAction::Continue
                }
                Event::Key(key) => self.handle_key(key),
                Event::Mouse(mouse) => {
                    if let Some(panel) = &mut self.permission_approval {
                        panel.handle_mouse(mouse);
                    }
                    UiAction::Continue
                }
                _ => UiAction::Continue,
            };
        }
        if self.verification_panel.is_some()
            || self.rewind_panel.is_some()
            || self.worktree_panel.is_some()
        {
            return match event {
                Event::Key(key) => self.handle_key(key),
                _ => UiAction::Continue,
            };
        }
        if let Some(panel) = &mut self.memory_panel {
            return match event {
                Event::Key(key) => self.handle_key(key),
                Event::Paste(text) => {
                    panel.paste(&text);
                    UiAction::Continue
                }
                _ => UiAction::Continue,
            };
        }
        if let Some(panel) = &mut self.mcp_panel {
            return match event {
                Event::Key(key) => self.handle_key(key),
                Event::Mouse(mouse) => {
                    panel.handle_mouse(mouse.kind);
                    UiAction::Continue
                }
                _ => UiAction::Continue,
            };
        }
        if let Some(popup) = &mut self.fork_picker {
            return match event {
                Event::Key(key) => self.handle_key(key),
                Event::Mouse(mouse) => {
                    popup.handle_mouse(mouse);
                    UiAction::Continue
                }
                _ => UiAction::Continue,
            };
        }
        if self.collaboration.is_open() {
            return self.handle_collaboration_event(event);
        }
        // Commit buffered text to its current editor before selection, cursor, or view changes.
        if !matches!(event, Event::Key(_))
            || matches!(&event, Event::Key(key) if key.kind == KeyEventKind::Press
                && !matches!(key.code, KeyCode::Char(_) | KeyCode::Enter | KeyCode::Tab))
        {
            self.finish_paste_burst();
        }
        if self.skill_management_open && matches!(event, Event::Mouse(_) | Event::Paste(_)) {
            return UiAction::Continue;
        }
        if self.handle_selection_event(&event) {
            return UiAction::Continue;
        }
        match event {
            Event::Paste(_) if self.app_settings.is_some() => UiAction::Continue,
            Event::Mouse(mouse) if self.app_settings.is_some() => {
                self.app_settings.as_mut().unwrap().handle_mouse(mouse)
            }
            Event::Paste(text) if self.sessions.is_some() => {
                self.sessions.as_mut().unwrap().paste(&text);
                UiAction::Continue
            }
            Event::Paste(text) if self.management.is_some() => {
                self.management.as_mut().unwrap().paste(&text);
                UiAction::Continue
            }
            Event::Paste(text) if self.composer_accepts_paste() => {
                self.apply_composer_paste(&text);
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
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
            && contains(self.collaboration.summary_area, mouse.column, mouse.row)
        {
            self.finish_paste_burst();
            self.collaboration.open();
            return;
        }
        if self.skill_management_open {
            return;
        }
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
        if let Some(popup) = &mut self.sessions {
            self.scroll_drag = None;
            popup.handle_mouse(mouse);
            return;
        }
        if !self.slash_suggestions().is_empty() {
            self.scroll_drag = None;
            return;
        }
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
            self.scroll_drag = None;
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
        let content = self.regions.conversation_content();
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
            && contains(content, mouse.column, mouse.row)
        {
            let y = usize::from(mouse.row - content.y);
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
                if self.disclosure_targets().contains(&target) {
                    self.toggle_activity(target);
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
        if contains(self.regions.conversation, mouse.column, mouse.row) {
            self.conversation_layout.anchor = None;
            if direction < 0 {
                self.conversation_scroll.scroll_up(3);
            } else {
                self.conversation_scroll.scroll_down(3);
            }
        }
    }

    fn slash_suggestions(&self) -> Vec<&'static SlashCommand> {
        let body = self.input.expanded_text();
        if !self.managed_commands
            || self.running
            || self.edit_input.is_some()
            || self.slash_completion_hidden
            || !body.starts_with('/')
            || body.contains(char::is_whitespace)
        {
            return Vec::new();
        }
        let mut suggestions = SLASH_COMMANDS
            .iter()
            .filter(|command| command.matches_prefix(&body))
            .collect::<Vec<_>>();
        suggestions.sort_by_key(|command| !command.accepts(&body));
        suggestions
    }

    fn reset_slash_completion(&mut self) {
        self.slash_selection = 0;
        self.slash_completion_hidden = false;
    }

    fn open_model_popup(&mut self, error: Option<Text>) {
        self.finish_paste_burst();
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
        self.finish_paste_burst();
        if self.running {
            self.model_access_notice = Some(ModelAccessNotice::SwitchWhileRunning);
        } else if !self.managed_commands {
            self.open_model_popup(Some(messages::ui_models_unmanaged().into()));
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
                        popup.error = Some(messages::ui_model_unavailable(reason).into());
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
        self.finish_paste_burst();
        self.scroll_drag = None;
        self.sessions = Some(SessionPopup::new(items));
    }

    fn refresh_session_items(&mut self, items: Vec<SessionListItem>) {
        if let Some(popup) = &mut self.sessions {
            popup.refresh(items);
        } else {
            self.open_sessions(items);
        }
    }

    fn handle_session_key(&mut self, key: KeyEvent) -> UiAction {
        match self
            .sessions
            .as_mut()
            .expect("session popup is open")
            .handle_key(key, self.running)
        {
            SessionAction::Continue => UiAction::Continue,
            SessionAction::Close => {
                self.sessions = None;
                UiAction::Continue
            }
            SessionAction::Ui(action) => action,
        }
    }

    fn disclosure_targets(&self) -> Vec<(usize, usize)> {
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
    fn toggle_activity(&mut self, (id, part): (usize, usize)) {
        if let Some(group) = self.conversation.group_mut(id) {
            group.manual = true;
            if part == 0 {
                group.set_expanded(!group.expanded);
            } else if let Some(ActivityNode::Tool(tool)) = group.node_mut(part - 1) {
                tool.expanded = !tool.expanded;
            }
        }
    }

    fn begin_task(&mut self, compact: bool) {
        self.delivery.compacting = compact;
        self.finish_paste_burst();
        self.model_access_notice = None;
        self.has_conversation_history = true;
        self.active_answer = None;
        self.content_scope = None;
        self.last_content_scope = None;
        self.process_scope = None;
        self.activity = RunActivity {
            phase: RunPhase::Processing(messages::activity_running()),
            ..RunActivity::default()
        };
        self.delivery.begin_turn();
        self.active_group = None;
        self.running = true;
    }

    fn begin_turn(&mut self, question: String) {
        self.begin_task(false);
        if !self.delivery.steering_enabled {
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

    fn begin_compaction(&mut self) {
        self.begin_task(true);
        self.activity.phase = RunPhase::Request { compaction: true };
        self.active_group = Some(
            self.conversation
                .push_activity(ActivityGroup::new(self.session_id.clone(), None)),
        );
    }

    fn finish_compaction(&mut self, result: Result<CompactionOutcome, TurnError>) {
        self.finish_process_preview(false);
        self.delivery.queue_ready = result.is_ok() && !self.activity.cancellation_requested;
        let edit_stop = self
            .edit_input
            .as_ref()
            .is_some_and(edit_input::Draft::stopping);
        if result.is_ok() && self.activity.cancellation_requested && !edit_stop {
            self.restore_queue_draft();
        }
        let (phase, outcome) = match &result {
            Ok(_) => (RunPhase::Completed, GroupOutcome::Completed),
            Err(TurnError::Cancelled) => (RunPhase::Cancelled, GroupOutcome::Cancelled),
            Err(_) => (RunPhase::Failed, GroupOutcome::Failed),
        };
        if let Some(id) = self.active_group {
            self.conversation
                .group_mut(id)
                .unwrap()
                .finish(outcome, !self.conversation_scroll.follow_tail);
        }
        match result {
            Ok(CompactionOutcome::Compacted(_)) => {
                self.conversation.push_product(
                    MessagePresentation::LocalNotice,
                    messages::ui_compact_completed(),
                );
            }
            Ok(CompactionOutcome::NothingToCompact) => {
                self.conversation.push_product(
                    MessagePresentation::LocalNotice,
                    messages::ui_compact_empty(),
                );
            }
            Err(TurnError::Cancelled) => {
                if !edit_stop {
                    self.restore_queue_draft();
                }
                self.conversation
                    .push_product(MessagePresentation::System, messages::ui_cancelled());
            }
            Err(error) => {
                self.conversation.push_product(
                    MessagePresentation::Error,
                    user_error_message(&error, self.access_context),
                );
                self.conversation.push_product(
                    MessagePresentation::LocalNotice,
                    messages::ui_compact_queue_paused(),
                );
            }
        };
        self.activity.finish(phase);
        self.delivery.compacting = false;
        self.running = false;
        self.content_scope = None;
        self.active_answer = None;
        self.flush_local_notices();
        if let Some(gauge) = self.context_gauge.as_mut()
            && gauge.phase == ContextGaugePhase::Compacting
        {
            gauge.phase = context_phase(gauge.tokens, gauge.threshold_tokens);
        }
    }

    fn finish_turn(&mut self, result: Result<clew::FinalAnswer, TurnError>) {
        self.finish_process_preview(false);
        self.model_access_notice = None;
        if let Some(id) = self.active_group {
            let reading = !self.conversation_scroll.follow_tail;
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
        self.delivery.queue_ready = result.is_ok() && !self.activity.cancellation_requested;
        if self.delivery.steering_enabled {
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
                let already_committed = self.delivery.active_turn_id.is_some_and(|turn| {
                    self.delivery
                        .committed_answers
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
                self.conversation
                    .push_product(MessagePresentation::System, messages::ui_cancelled());
            }
            Err(error) => {
                self.activity.finish(RunPhase::Failed);
                let preparation_error = self
                    .turn_model
                    .as_ref()
                    .and_then(|state| state.error.lock().unwrap().clone());
                self.conversation.push_product(
                    MessagePresentation::Error,
                    preparation_error
                        .as_ref()
                        .map(|error| messages::ui_session_not_ready(error))
                        .unwrap_or_else(|| user_error_message(&error, self.access_context)),
                );
            }
        }
        self.running = false;
        self.flush_local_notices();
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

    #[cfg(test)]
    fn observe_cancellation(&mut self, cancellation: &TurnCancellation) {
        self.observe_cancellation_state(cancellation.is_cancelled());
    }

    fn observe_cancellation_state(&mut self, cancelled: bool) {
        if self.running && !self.activity.terminal() && cancelled {
            self.activity.cancellation_requested = true;
            if let Some(id) = self.active_group {
                self.conversation.group_mut(id);
            }
        }
    }

    fn return_to_latest(&mut self) {
        self.release_reading_selection();
        self.conversation_scroll.jump_to_end();
        self.conversation_unread = 0;
        self.conversation_layout.anchor = None;
        self.latest_region = Rect::default();
    }

    fn update_regions(&mut self) {
        let regions = TuiRegions {
            conversation: self.body_area,
        };
        if self.regions != regions {
            self.scroll_drag = None;
            self.latest_region = Rect::default();
        }
        self.regions = regions;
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
            RunObservation::SessionNotice { message } => {
                self.conversation
                    .push_product(MessagePresentation::LocalNotice, message);
            }
            RunObservation::HookNotice { notice } => {
                let text: Text = format!("Hook {}: {}", notice.event, notice.message).into();
                if let Some(id) = self.hook_notice_entry.take() {
                    self.conversation
                        .messages
                        .retain(|message| message.id != id);
                }
                self.hook_notice_entry = Some(
                    self.conversation
                        .push_product(MessagePresentation::LocalNotice, text),
                );
            }
            RunObservation::CommandActivity { activity } => {
                if activity.thread_id == self.thread_id && activity.session_id == self.session_id {
                    self.conversation.observe_command_activity(activity);
                }
            }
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
                    || self
                        .delivery
                        .active_turn_id
                        .is_some_and(|active| active != turn_id)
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
                self.delivery.active_turn_id = Some(turn_id);
            }
            RunObservation::UserInputEdited {
                thread_id,
                session_id,
                receipt,
                retained_conversation,
                ..
            } => {
                if thread_id.as_str() == self.thread_id && session_id.as_str() == self.session_id {
                    edit_input::committed(self, receipt, retained_conversation);
                }
            }
            RunObservation::UserInputEditRejected {
                thread_id,
                session_id,
                operation_id,
                input_id,
                code,
                unknown,
            } => {
                if thread_id.as_str() == self.thread_id && session_id.as_str() == self.session_id {
                    edit_input::rejected(self, &operation_id, &input_id, &code, unknown);
                }
            }
            RunObservation::PeerThreadMessage { .. } => {}
            RunObservation::UserMessageRecorded {
                thread_id,
                session_id,
                turn_id,
                input_id,
                content,
                attachments,
            } => {
                self.record_user_message(
                    thread_id.as_str(),
                    session_id.as_str(),
                    turn_id,
                    input_id,
                    display_user_input(content, attachments.len()),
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
                    self.delivery.active_turn_id = Some(record.turn_id());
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
                // Child agents keep their own usage; only the main-thread session
                // contributes to `/usage` totals.
                match record.event() {
                    TraceEvent::ModelUsageMeasured { .. }
                        if record.session_id().as_str() != self.session_id => {}
                    event => self.observe_context(event),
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
                    if self.active_answer.is_none()
                        && self.content_scope.is_none()
                        && self.process_scope.is_none()
                    {
                        self.flush_local_notices();
                    }
                    let group = self.conversation.group(id).unwrap();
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
                approval,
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
                detail.approval = approval;
            }
        }
    }

    fn usage_notice(&self) -> Text {
        let Some(last) = self.usage.last.as_ref() else {
            return if self.usage.history_incomplete {
                Text::Lines(vec![
                    messages::ui_usage_no_recorded_sample().into(),
                    messages::ui_usage_history_incomplete().into(),
                ])
            } else {
                messages::ui_usage_no_sample().into()
            };
        };
        let model = last
            .model
            .as_ref()
            .map(|model| model.model.clone())
            .unwrap_or_else(|| {
                self.model_presentation
                    .as_ref()
                    .map_or_else(|| "-".to_owned(), |presentation| presentation.name.clone())
            });
        let session_ratio = usage_ratio(
            self.usage.input_tokens,
            self.usage.cached_total(),
            Some(self.usage.cache_write_input_tokens),
        );
        let last_ratio = usage_ratio(
            last.input_tokens,
            last.cached_input_tokens,
            last.cache_write_input_tokens,
        );
        let mut lines = vec![
            messages::ui_usage_session(
                usage_cache_write(Some(self.usage.cache_write_input_tokens)),
                self.usage.billed_input_tokens,
                self.usage.output_tokens,
                session_ratio,
                self.usage.requests,
            )
            .into(),
            messages::ui_usage_last(
                usage_cache_write(last.cache_write_input_tokens),
                last.billed_input_tokens(),
                model,
                last.output_tokens,
                last_ratio,
            )
            .into(),
        ];
        lines.push(messages::ui_usage_trend_title().into());
        for (index, sample) in self.usage.recent.iter().enumerate() {
            let changes: Text = match sample.context.as_ref().and_then(|c| c.changes.as_ref()) {
                None => messages::ui_usage_prefix_unknown().into(),
                Some(changes) if changes.is_empty() => messages::ui_usage_prefix_stable().into(),
                Some(changes) => Text::Literal(
                    changes
                        .iter()
                        .map(|change| self.locale.text(&prefix_change_text(*change)))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
            };
            lines.push(
                messages::ui_usage_trend_row(
                    changes,
                    index as u64 + 1,
                    sample.billed_input_tokens(),
                    usage_ratio(
                        sample.input_tokens,
                        sample.cached_input_tokens,
                        sample.cache_write_input_tokens,
                    ),
                    sample.cached_input_tokens.map_or_else(
                        || messages::ui_usage_unreported().into(),
                        |v| Text::Literal(v.to_string()),
                    ),
                    sample
                        .cache_write_input_tokens
                        .map_or_else(|| "none".into(), |v| Text::Literal(v.to_string())),
                )
                .into(),
            );
        }
        if let Some(context) = self.usage.recent.back().and_then(|s| s.context.as_ref()) {
            lines.push(messages::ui_usage_context_title().into());
            let total = context.estimate.total();
            for (category, tokens) in [
                (
                    Text::from(messages::ui_usage_prefix_rules()),
                    context.estimate.rules,
                ),
                (
                    Text::from(messages::ui_usage_prefix_tools()),
                    context.estimate.tools,
                ),
                (
                    Text::from(messages::ui_usage_category_images()),
                    context.estimate.images,
                ),
                (
                    Text::from(messages::ui_usage_category_history()),
                    context.estimate.history,
                ),
            ] {
                let share = if total == 0 {
                    "—".into()
                } else {
                    format!("{:.1}%", tokens as f64 / total as f64 * 100.0)
                };
                lines.push(messages::ui_usage_context_row(category, share, tokens).into());
            }
        } else {
            lines.push(messages::ui_usage_context_unavailable().into());
        }
        if self.usage.history_incomplete {
            lines.push(messages::ui_usage_history_incomplete().into());
        }
        Text::Lines(lines)
    }

    fn observe_context(&mut self, event: &TraceEvent) {
        match event {
            TraceEvent::ModelUsageMeasured {
                context,
                ordinary,
                model,
                input_tokens,
                cached_input_tokens,
                cache_write_input_tokens,
                output_tokens,
            } => {
                let sample = UsageSample {
                    context: context.clone(),
                    model: model.clone(),
                    input_tokens: *input_tokens,
                    cached_input_tokens: *cached_input_tokens,
                    cache_write_input_tokens: *cache_write_input_tokens,
                    output_tokens: *output_tokens,
                };
                if *ordinary {
                    self.usage.record(sample);
                } else {
                    self.usage.record_auxiliary(sample);
                }
            }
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
                let text: Text =
                    messages::timeline_checkpoint(format!("#{checkpoint_sequence}")).into();
                if let Some(id) = self.active_group.filter(|_| self.running) {
                    self.conversation.continue_activity(id, self.active_answer);
                    self.conversation
                        .group_mut(id)
                        .unwrap()
                        .push_node(ActivityNode::Checkpoint(text));
                } else {
                    self.conversation
                        .push_product(MessagePresentation::Checkpoint, text);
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

#[cfg(test)]
fn user_error(error: &TurnError) -> String {
    LocaleSnapshot::new("zh-Hans")
        .unwrap()
        .format(&user_error_message(
            error,
            crate::access_diagnostics::AccessContext::Generic,
        ))
}
fn user_error_message(
    error: &TurnError,
    context: crate::access_diagnostics::AccessContext,
) -> clew::i18n::Message {
    match error {
        TurnError::RepeatedToolCalls => messages::ui_repeated_tool_calls(),
        TurnError::Cancelled => messages::ui_cancelled(),
        TurnError::Model {
            kind,
            reason,
            facts,
            ..
        } => crate::access_diagnostics::failure_message_with_reason(
            *kind,
            *reason,
            *facts,
            context,
            crate::access_diagnostics::Operation::Generation,
        ),
        TurnError::History(_) => messages::ui_history_error(),
        TurnError::Skills(error) => messages::skills_error(error.to_string()),
        TurnError::ProjectInstructions(error) => {
            messages::runtime_project_instructions(error.to_string())
        }
        TurnError::ContextLimitExceeded {
            limit_bytes,
            actual_bytes,
        } => messages::ui_byte_error(*actual_bytes as u64, *limit_bytes as u64),
        TurnError::ContextTokenLimitExceeded {
            limit_tokens,
            actual_tokens,
        } => messages::ui_token_error(*actual_tokens as u64, *limit_tokens as u64),
        TurnError::CompactionFailed { .. } => messages::ui_compact_error(),
        TurnError::IneffectiveCompaction { .. } => messages::ui_compact_ineffective(),
        TurnError::ContextLimitExceededAfterCompaction { .. } => messages::ui_compact_limit(),
        TurnError::ContextTokenLimitExceededAfterCompaction { .. } => {
            messages::ui_compact_token_limit()
        }
        TurnError::ThreadStore(_) => messages::ui_persistence(),
        TurnError::SessionUnavailableAfterPersistenceFailure => messages::ui_persistence_session(),
    }
}

#[cfg(test)]
mod access_feedback_regression {
    #[test]
    fn rejected_reasoning_keeps_http_evidence_and_guides_model_selection() {
        let error = clew::ModelError::with_reason(
            clew::ModelErrorKind::RequestRejected,
            clew::ModelErrorReason::UnsupportedReasoningEffort,
            "private-key-and-prompt",
        )
        .with_facts(clew::ModelFailureFacts::HttpStatus(400));
        let rendered = super::user_error(&error.into());
        assert!(rendered.contains("HTTP 400"), "{rendered}");
        assert!(rendered.contains("思考参数"), "{rendered}");
        assert!(rendered.contains("/models"), "{rendered}");
        assert!(!rendered.contains("private-key-and-prompt"));
    }
    #[test]
    fn live_turn_uses_explicit_provider_context_and_keeps_http_evidence() {
        let mut metadata = super::tests::metadata();
        metadata.access_context = crate::access_diagnostics::AccessContext::Deepseek;
        let mut state = super::TuiState::new(metadata);
        let error = clew::ModelError::new(clew::ModelErrorKind::RequestRejected, "private-key")
            .with_facts(clew::ModelFailureFacts::HttpStatus(402));
        state.finish_turn(Err(error.into()));
        let rendered = state
            .conversation
            .messages
            .iter()
            .map(|message| {
                message
                    .product
                    .as_ref()
                    .map_or_else(|| message.source.clone(), |text| state.locale.text(text))
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(rendered.contains("HTTP 402"));
        assert!(rendered.contains("余额"));
        assert!(!rendered.contains("private-key"));
    }
    #[test]
    fn model_failure_is_actionable_and_never_echoes_raw_diagnostic() {
        let error = clew::ModelError::new(
            clew::ModelErrorKind::Authentication,
            "secret-key-and-private-prompt",
        );
        let rendered = super::user_error(&error.into());
        assert!(rendered.contains("认证"), "{rendered}");
        assert!(rendered.contains("/configure"), "{rendered}");
        assert!(!rendered.contains("secret-key"));
    }
}

fn display_user_input(mut content: String, attachments: usize) -> String {
    if attachments > 0 {
        if !content.is_empty() {
            content.push('\n');
        }
        match attachments {
            1 => content.push_str("[Image attachment]"),
            n => content.push_str(&format!("[{n} image attachments]")),
        }
    }
    content
}

fn project_restored_conversation(
    conversation: &mut Conversation,
    entries: &[RestoredConversationEntry],
    live: bool,
) {
    let mut restored_scope: Option<(String, u64)> = None;
    let mut restored_group: Option<usize> = None;
    let mut restored_answer: Option<usize> = None;
    for entry in entries {
        match entry {
            RestoredConversationEntry::TurnStarted {
                session_id,
                turn_id,
                task_kind,
            } => {
                restored_scope = Some((session_id.clone(), *turn_id));
                restored_group = if *task_kind == TaskKind::Compact {
                    let id = conversation
                        .push_activity(ActivityGroup::new(session_id.clone(), Some(*turn_id)));
                    conversation
                        .group_mut(id)
                        .unwrap()
                        .push_node(ActivityNode::Checkpoint(
                            messages::ui_command_compact().into(),
                        ));
                    Some(id)
                } else {
                    None
                };
                restored_answer = None;
                continue;
            }
            RestoredConversationEntry::TurnCompleted { elapsed_ms } => {
                if let (Some(id), Some(elapsed_ms)) = (restored_answer.take(), *elapsed_ms) {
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
                            RestoredConversationEntry::TurnCancelled => GroupOutcome::Cancelled,
                            RestoredConversationEntry::Interrupted => GroupOutcome::Interrupted,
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
                    conversation
                        .push_activity(ActivityGroup::new(session_id.clone(), Some(*turn_id)))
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
                node.status = if tool.outcome_unknown {
                    ToolStatus::Unknown
                } else if live && tool.output.is_none() {
                    ToolStatus::Unrecorded
                } else if tool.output.is_none() {
                    ToolStatus::Unknown
                } else if tool.is_error {
                    ToolStatus::Failure
                } else {
                    ToolStatus::Success
                };
                let key = (tool.session_id.clone(), tool.call_id);
                conversation.tools.insert(
                    key,
                    ToolDetail {
                        tool_name: tool.tool_name.clone(),
                        arguments: Some(tool.arguments.clone()),
                        output: tool.output.clone(),
                        approval: tool.approval.clone(),
                        is_error: tool.is_error,
                        command_state_unknown: !live,
                        ..ToolDetail::default()
                    },
                );
                continue;
            }
            RestoredConversationEntry::ToolCalls { .. }
            | RestoredConversationEntry::ToolOutput { .. } => continue,
            RestoredConversationEntry::CommandActivity(activity) => {
                let mut activity = activity.clone();
                if !live && activity.state != clew::command_activity::CommandActivityState::Exited {
                    activity.state = clew::command_activity::CommandActivityState::Unknown;
                    activity.continuation = clew::command_activity::CommandContinuation::Notify;
                }
                conversation.observe_command_activity(activity);
                continue;
            }
            RestoredConversationEntry::PeerThreadMessage(_) => {
                continue;
            }
            RestoredConversationEntry::CollaborationMessage(message) => {
                if live {
                    conversation.push_product(
                        MessagePresentation::System,
                        Text::Lines(vec![
                            messages::agents_source(
                                &message.source.session_id,
                                &message.source.thread_id,
                            )
                            .into(),
                            message.content.clone().into(),
                        ]),
                    );
                }
                continue;
            }
            RestoredConversationEntry::SessionBoundary(_) => {
                restored_scope = None;
                restored_group = None;
            }
            RestoredConversationEntry::CompactionBoundary { sequence } => {
                if let Some(id) = restored_group {
                    conversation.continue_activity(id, None);
                    conversation
                        .group_mut(id)
                        .unwrap()
                        .push_node(ActivityNode::Checkpoint(
                            messages::timeline_checkpoint(sequence.map_or_else(
                                || Text::from(messages::timeline_unknown_sequence()),
                                |value| Text::from(format!("#{value}")),
                            ))
                            .into(),
                        ));
                    continue;
                }
            }
            _ => {}
        }
        match entry {
            RestoredConversationEntry::UserMessage(content)
            | RestoredConversationEntry::UserMessageWithImages { content, .. } => {
                let shown;
                let content = if let RestoredConversationEntry::UserMessageWithImages {
                    attachments,
                    ..
                } = entry
                {
                    shown = display_user_input(content.clone(), attachments.len());
                    &shown
                } else {
                    content
                };
                conversation.push_message(
                    MessagePresentation::User,
                    "You (recovered)",
                    content,
                    DeliveryState::Delivered,
                );
                if let Some((session, turn)) = &restored_scope
                    && restored_group.is_none()
                {
                    restored_group = Some(
                        conversation
                            .push_activity(ActivityGroup::new(session.clone(), Some(*turn))),
                    );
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
        let (presentation, body): (MessagePresentation, Text) = match entry {
            RestoredConversationEntry::SessionBoundary(session_id) => (
                MessagePresentation::Checkpoint,
                messages::ui_session_boundary(session_id).into(),
            ),
            RestoredConversationEntry::CompactionBoundary { sequence } => (
                MessagePresentation::Checkpoint,
                messages::timeline_checkpoint(sequence.map_or_else(
                    || Text::from(messages::timeline_unknown_sequence()),
                    |value| Text::from(format!("#{value}")),
                ))
                .into(),
            ),
            RestoredConversationEntry::CallOutcomeUnknown => (
                MessagePresentation::System,
                messages::ui_restored_unknown().into(),
            ),
            RestoredConversationEntry::TurnFailed(kind) => (
                MessagePresentation::System,
                messages::ui_restored_failure(kind.to_string()).into(),
            ),
            RestoredConversationEntry::TurnCancelled => (
                MessagePresentation::System,
                messages::ui_restored_cancel().into(),
            ),
            RestoredConversationEntry::Interrupted => (
                MessagePresentation::System,
                messages::ui_restored_interrupt().into(),
            ),
            _ => unreachable!("content and activity entries were projected above"),
        };
        conversation.push_product(presentation, body);
    }
    if let Some(id) = restored_group {
        conversation.group_mut(id).unwrap().finish(
            if live {
                GroupOutcome::RecordedOpen
            } else {
                GroupOutcome::Interrupted
            },
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use clew::{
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
        ContextGaugePhase, EventReader, ManagedTuiContext, ScrollViewport, SessionListItem, Text,
        ToolDetail, TuiMetadata, TuiRegions, TuiState, UiAction, billed_input_tokens, draw,
        draw_body, format_session_activity, messages, refresh_sessions, rename_session,
        usage_ratio, wrap_conversation,
    };

    #[test]
    fn mcp_command_is_idle_read_only_and_modal_without_steering_or_paste() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/mcp".to_owned().into();
        assert!(matches!(
            state.handle_local_command(),
            Some(UiAction::OpenMcpCatalog)
        ));
        state.open_mcp_catalog(None, None, None);
        assert!(!state.escape_cancels_turn());
        state.input = "preserved draft".to_owned().into();
        assert!(matches!(
            state.handle_event(Event::Paste("private unsent test".into())),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_event(Event::Key(KeyEvent::new(
                KeyCode::Char('g'),
                KeyModifiers::CONTROL
            ))),
            UiAction::Continue
        ));
        assert!(!state.collaboration.is_open());
        assert_eq!(state.input.expanded_text(), "preserved draft");
        state.handle_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(state.mcp_panel.is_none());
        assert_eq!(state.input.expanded_text(), "preserved draft");

        state.running = true;
        state.input = "/mcp".to_owned().into();
        assert!(matches!(
            state.handle_local_command(),
            Some(UiAction::Continue)
        ));
        assert!(state.mcp_panel.is_none());
    }

    fn rendered_conversation(state: &TuiState) -> String {
        state
            .conversation
            .messages
            .iter()
            .map(|message| {
                message
                    .product
                    .as_ref()
                    .map_or_else(|| message.source.clone(), |text| state.locale.text(text))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn state() -> TuiState {
        TuiState::new(metadata())
    }
    #[test]
    fn rewind_command_and_empty_double_escape_never_submit_model_input() {
        let mut s = state();
        s.managed_commands = true;
        s.input = "/rewind".to_owned().into();
        assert!(matches!(
            s.handle_local_command(),
            Some(UiAction::OpenRewind)
        ));
        s.input.clear();
        let now = std::time::Instant::now();
        assert!(matches!(
            s.handle_key_at(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), now),
            UiAction::Continue
        ));
        assert!(matches!(
            s.handle_key_at(
                KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                now + Duration::from_millis(100)
            ),
            UiAction::OpenRewind
        ));
        s.input = "unsent draft".to_owned().into();
        assert!(matches!(
            s.handle_key_at(
                KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                now + Duration::from_millis(200)
            ),
            UiAction::Continue
        ));
        s.running = true;
        assert!(matches!(
            s.handle_key_at(
                KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                now + Duration::from_millis(250)
            ),
            UiAction::Continue
        ));
    }

    #[test]
    fn hooks_local_management_and_single_status_slot() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join(".clew")).unwrap();
        std::fs::write(repo.join(".clew/hooks.json"), r#"{"hooks":{}}"#).unwrap();
        let root = clew::local_data_root::LocalDataRoot::new(dir.path().join("data"));
        let binding = clew::RepositoryBinding::new(&repo).unwrap();
        let managed = ManagedTuiContext {
            collaboration: None,
            catalog: clew::ConversationCatalog::with_data_root(&root, binding).unwrap(),
            current_path: None,
            model_management: None,
            policy_store: None,
        };
        let mut state = state();
        state.repository_root = repo.display().to_string();
        super::hooks::manage(&mut state, "/hooks", Some(&managed));
        assert!(rendered_conversation(&state).contains("REVIEW REQUIRED"));
        let manager = clew::hooks::HookManager::new(root, repo);
        let hash = manager.sources()[1].hash.clone();
        super::hooks::manage(
            &mut state,
            &format!("/hooks trust project {hash}"),
            Some(&managed),
        );
        assert!(manager.sources()[1].trusted);
        super::hooks::manage(&mut state, "/hooks revoke project", Some(&managed));
        assert!(!manager.sources()[1].trusted);
        state.input = "/hooks disable global".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Verification(_) | UiAction::Hooks(_)
        ));
        let count = state.conversation.messages.len();
        state.observe(clew::RunObservation::HookNotice {
            notice: clew::hooks::HookNotice {
                event: "Stop".into(),
                message: "triggered".into(),
            },
        });
        state.observe(clew::RunObservation::HookNotice {
            notice: clew::hooks::HookNotice {
                event: "Stop".into(),
                message: "failed after turn".into(),
            },
        });
        assert_eq!(state.conversation.messages.len(), count + 1);
        assert!(rendered_conversation(&state).contains("failed after turn"));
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
                            if !(20..100).contains(&x) {
                                // Modal shells retain their original footer spacing;
                                // the unobstructed shell now places dock/input one row lower.
                                let background_y = if y >= state.body_area.bottom()
                                    && y < state.input_region.bottom()
                                {
                                    y + 1
                                } else {
                                    y
                                };
                                assert_eq!(
                                    buffer[(x, y)].symbol(),
                                    background[(x, background_y)].symbol()
                                );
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
    fn folded_paste_submits_body_and_restores_original_draft() {
        let mut state = state();
        let body = "line one\nline two\nline three";
        state.handle_event(Event::Paste(body.to_owned()));
        assert_ne!(state.input.text, body);
        let display = state.input.text.clone();
        let UiAction::Submit(sent) =
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        else {
            panic!("paste should submit");
        };
        assert_eq!(sent, body);
        state.restore_submitted_draft(sent);
        assert_eq!(state.input.text, display);
    }

    #[test]
    fn folded_paste_and_expanded_paste_preserve_single_line_whitespace_on_submit() {
        for expand in [false, true] {
            let mut state = state();
            let body = format!("  {}\t ", "x".repeat(151));
            state.handle_event(Event::Paste(body.clone()));
            if expand {
                state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
            }
            let UiAction::Submit(sent) =
                state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            else {
                panic!("submit body");
            };
            assert_eq!(sent, body);
        }
    }

    #[test]
    fn folded_paste_queue_and_steer_keep_body_and_recover_blocks() {
        for key in [KeyCode::Tab, KeyCode::Enter] {
            let mut state = state();
            state.running = true;
            state.delivery.steering_enabled = true;
            let body = "/new\n\tsecond\nthird";
            state.handle_event(Event::Paste(body.to_owned()));
            let display = state.input.text.clone();
            assert_ne!(display, body);
            let action = state.handle_key(KeyEvent::new(key, KeyModifiers::NONE));
            if key == KeyCode::Tab {
                assert!(matches!(action, UiAction::Continue));
                assert_eq!(state.delivery.pending_inputs.queued()[0].content(), body);
                state.restore_queue_draft();
            } else {
                let UiAction::Submit(sent) = action else {
                    panic!("expected steer body");
                };
                assert_eq!(sent, body);
                let input = state.delivery.pending_inputs.create(sent).unwrap();
                state.remember_submitted_input(&input);
                state
                    .delivery
                    .pending_inputs
                    .register_pending(input.clone(), 0);
                state
                    .delivery
                    .pending_inputs
                    .reject(input.id(), "fixture rejection");
                state.recover_rejected_draft();
            }
            assert_eq!(state.input.expanded_text(), body);
            assert_eq!(state.input.text, display);
        }
    }

    #[test]
    fn folded_paste_alt_enter_expands_but_modal_and_shift_enter_keep_their_roles() {
        let mut state = state();
        let body = "one\ntwo\nthree";
        state.handle_event(Event::Paste(body.to_owned()));
        let display = state.input.text.clone();
        state.open_models();
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        assert_eq!(state.input.text, display);
        state.models = None;
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT)),
            UiAction::Continue
        ));
        assert_eq!(state.input.text, body);
        state.input.clear();
        state.handle_event(Event::Paste(body.to_owned()));
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(state.input.expanded_text(), format!("{body}\n"));
        assert!(!state.input.paste_ranges().is_empty());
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
        assert_eq!(state.input.expanded_text(), "/new\n\n中文\t尾");
        assert!(
            matches!(state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::Submit(text) if text == "/new\n\n中文\t尾")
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
    fn paste_burst_multiline_keys_do_not_submit_existing_draft() {
        let mut state = state();
        state.input = "existing draft: ".to_owned().into();
        let now = std::time::Instant::now();
        for (index, code) in [
            KeyCode::Char('a'),
            KeyCode::Char('b'),
            KeyCode::Enter,
            KeyCode::Enter,
            KeyCode::Char('中'),
            KeyCode::Tab,
            KeyCode::Char('尾'),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(
                matches!(
                    state.handle_key_at(
                        KeyEvent::new(code, KeyModifiers::NONE),
                        now + Duration::from_millis(index as u64)
                    ),
                    UiAction::Continue
                ),
                "paste event {index} must not submit"
            );
        }
        assert!(state.flush_paste_burst_if_due(now + Duration::from_millis(200)));
        assert_eq!(state.input.expanded_text(), "existing draft: ab\n\n中\t尾");
        assert!(!state.input.paste_ranges().is_empty());
        assert!(
            matches!(state.handle_key_at(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            now + Duration::from_millis(250)), UiAction::Submit(text) if text == "existing draft: ab\n\n中\t尾")
        );
    }

    #[test]
    fn paste_burst_short_chinese_first_line_does_not_submit() {
        let mut state = state();
        let now = std::time::Instant::now();
        let first_line = "两部分都处理好了：";
        for (index, ch) in first_line.chars().enumerate() {
            assert!(matches!(
                state.handle_key_at(
                    KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
                    now + Duration::from_millis(index as u64)
                ),
                UiAction::Continue
            ));
        }
        assert!(
            matches!(
                state.handle_key_at(
                    KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                    now + Duration::from_millis(first_line.chars().count() as u64)
                ),
                UiAction::Continue
            ),
            "short Chinese paste line must not submit"
        );
        assert_eq!(state.input.text, "两部分都处理好了：\n");
    }

    #[test]
    fn paste_burst_short_ime_keeps_slow_enter_and_captures_fast_tab() {
        let mut state = state();
        let now = std::time::Instant::now();
        state.handle_key_at(KeyEvent::new(KeyCode::Char('中'), KeyModifiers::NONE), now);
        assert_eq!(state.input.text, "中");
        assert!(
            matches!(state.handle_key_at(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            now + Duration::from_millis(20)), UiAction::Submit(text) if text == "中")
        );
        state.running = true;
        state.delivery.steering_enabled = true;
        state.handle_key_at(
            KeyEvent::new(KeyCode::Char('文'), KeyModifiers::NONE),
            now + Duration::from_millis(30),
        );
        assert!(matches!(
            state.handle_key_at(
                KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
                now + Duration::from_millis(31)
            ),
            UiAction::Continue
        ));
        assert_eq!(state.input.text, "文\t");
        assert!(state.delivery.pending_inputs.queued().is_empty());
    }

    #[test]
    fn paste_burst_tick_flushes_single_char_and_keeps_slow_enter_normal() {
        let mut state = state();
        let now = std::time::Instant::now();
        state.handle_key_at(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE), now);
        assert!(state.input.text.is_empty());
        assert!(state.flush_paste_burst_if_due(now + super::PasteBurst::recommended_flush_delay()));
        assert_eq!(state.input.text, "x");
        assert!(
            matches!(state.handle_key_at(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            now + Duration::from_millis(200)), UiAction::Submit(text) if text == "x")
        );
    }

    #[test]
    fn paste_burst_ime_and_ascii_transition_preserve_all_characters() {
        let mut state = state();
        let now = std::time::Instant::now();
        state.handle_key_at(KeyEvent::new(KeyCode::Char('中'), KeyModifiers::NONE), now);
        assert_eq!(state.input.text, "中");
        for (index, ch) in "文a汉字尾".chars().enumerate() {
            state.handle_key_at(
                KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
                now + Duration::from_millis(index as u64 + 1),
            );
        }
        state.flush_paste_burst_if_due(now + Duration::from_millis(200));
        assert_eq!(state.input.text, "中文a汉字尾");
    }

    #[test]
    fn paste_burst_explicit_paste_cursor_and_view_changes_keep_draft_order() {
        let mut state = state();
        let now = std::time::Instant::now();
        state.handle_key_at(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE), now);
        state.handle_event(Event::Paste("中\r\n尾".into()));
        assert_eq!(state.input.text, "a中\n尾");
        assert!(!state.paste_burst.is_active());
        state.handle_key_at(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE), now);
        state.handle_key_at(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE), now);
        assert_eq!(state.input.text, "a中\n尾b");
        state.handle_key_at(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE), now);
        state.open_sessions(Vec::new());
        assert_eq!(state.input.text, "a中\n尾cb");
        assert!(!state.paste_burst.is_active());
        assert!(!state.flush_paste_burst_if_due(now + Duration::from_millis(200)));
        state.sessions = None;
        state.handle_key_at(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE), now);
        state.handle_key_at(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), now);
        assert!(state.input.text.is_empty());
        assert!(!state.flush_paste_burst_if_due(now + Duration::from_millis(200)));
    }

    #[test]
    fn paste_burst_running_tab_is_text_but_deliberate_tab_still_queues() {
        let mut state = state();
        state.running = true;
        state.delivery.steering_enabled = true;
        let now = std::time::Instant::now();
        for (index, code) in [
            KeyCode::Char('a'),
            KeyCode::Tab,
            KeyCode::Enter,
            KeyCode::Char('b'),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(matches!(
                state.handle_key_at(
                    KeyEvent::new(code, KeyModifiers::NONE),
                    now + Duration::from_millis(index as u64)
                ),
                UiAction::Continue
            ));
        }
        state.flush_paste_burst_if_due(now + Duration::from_millis(200));
        assert_eq!(state.input.text, "a\t\nb");
        assert!(state.delivery.pending_inputs.queued().is_empty());
        state.handle_key_at(
            KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE),
            now + Duration::from_millis(250),
        );
        assert_eq!(state.delivery.pending_inputs.queued().len(), 1);
    }

    #[test]
    fn paste_burst_leading_enter_without_context_is_still_submit() {
        // No terminal marker or preceding text: this is indistinguishable from a deliberate Enter.
        let mut state = state();
        state.input = "existing draft".to_owned().into();
        assert!(
            matches!(state.handle_key_at(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            std::time::Instant::now()), UiAction::Submit(text) if text == "existing draft")
        );
    }

    #[tokio::test]
    async fn paste_burst_tick_updates_escape_without_acknowledging_another_event() {
        use futures::{StreamExt, channel::mpsc::unbounded};
        let mut state = state();
        state.running = true;
        state.delivery.steering_enabled = true;
        let cancellation = clew::TurnCancellation::new();
        let (sender, source) = unbounded();
        let mut reader = super::EventReader::from_stream(
            source,
            std::sync::Arc::new(std::sync::Mutex::new(Some(cancellation.clone()))),
        );
        sender
            .unbounded_send(Ok(Event::Key(KeyEvent::new(
                KeyCode::Char('x'),
                KeyModifiers::NONE,
            ))))
            .unwrap();
        let now = std::time::Instant::now();
        let Event::Key(key) = reader.events.next().await.unwrap().unwrap() else {
            panic!("key");
        };
        state.handle_key_at(key, now);
        reader.acknowledge(state.escape_cancels_turn());
        assert!(!state.escape_cancels_turn());
        state.flush_paste_burst_if_due(now + Duration::from_millis(200));
        reader.update_cancel_route(state.escape_cancels_turn());
        assert_eq!(state.input.text, "x");
        for _ in 0..2 {
            sender
                .unbounded_send(Ok(Event::Key(KeyEvent::new(
                    KeyCode::Esc,
                    KeyModifiers::NONE,
                ))))
                .unwrap();
        }
        let event = reader.events.next().await.unwrap().unwrap();
        assert!(cancellation.is_cancelled());
        reader.update_cancel_route(true);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), reader.events.next())
                .await
                .is_err(),
            "tick route updates must not acknowledge a waiting event"
        );
        state.handle_event(event);
        reader.acknowledge(state.escape_cancels_turn());
        assert!(reader.events.next().await.is_some());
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
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        for (width, height) in [(80, 30), (20, 18), (12, 9), (80, 30)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            assert!(state.input_region.height <= 7);
            assert_eq!(
                state.input_region.bottom(),
                height - super::help_height(height).min(2)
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
    fn input_editing_tracks_drawn_wrap_width_after_resize_and_edge_focus() {
        let mut state = state();
        state.input = "中文abcdef".to_owned().into();
        let mut terminal = Terminal::new(TestBackend::new(14, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        // Eight content columns: the first row is 中文abcd, the second is ef.
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!((cursor.x, cursor.y), (6, state.input_region.y + 2));
        state.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(state.input.cursor_byte, "中".len());
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!((cursor.x, cursor.y), (6, state.input_region.y + 1));

        let mut terminal = Terminal::new(TestBackend::new(12, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        // Six columns after redraw: 中文ab / cdef. Down preserves column two.
        state.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(state.input.cursor_byte, "中文abcd".len());
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!((cursor.x, cursor.y), (6, state.input_region.y + 2));
        assert_eq!(
            terminal.backend().buffer()[(cursor.x, cursor.y)].symbol(),
            "e"
        );

        let cursor_byte = state.input.cursor_byte;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: state.input_region.x,
            row: state.input_region.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.input.cursor_byte, cursor_byte);
        render_at(&mut state, 11, 8);
        assert_eq!(state.input_region, Rect::default());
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
    fn composer_help_spacing_follows_visible_bottom_row_in_each_locale() {
        for language in ["zh-Hans", "zh-Hant", "en"] {
            for (scenario, width, height, expected_help, has_hint) in [
                ("plain", 100, 32, 2, false),
                ("feedback", 100, 32, 2, false),
                ("five_rows", 100, 32, 2, false),
                ("six_rows", 100, 32, 2, true),
                ("overflow", 100, 32, 2, true),
                ("crowded_feedback", 40, 16, 2, false),
                ("narrow_overflow", 12, 24, 2, false),
                ("low", 100, 15, 2, false),
                ("running", 100, 32, 2, false),
                ("popup", 100, 32, 3, false),
            ] {
                let mut state = state();
                state.locale = clew::i18n::LocaleSnapshot::new(language).unwrap();
                if matches!(scenario, "five_rows" | "six_rows") {
                    state.input.insert("a\nb\nc\nd\ne");
                    if scenario == "six_rows" {
                        state.input.insert("\nf");
                    }
                }
                if matches!(scenario, "overflow" | "narrow_overflow" | "running") {
                    state.input.insert("a\nb\nc\nd\ne\nf\ng");
                }
                if scenario == "crowded_feedback" {
                    state.delivery.steering_enabled = true;
                    state.input.insert("a\nb\nc\nd\ne");
                    state.report_input_feedback(super::ComposerFeedback::UnknownCommand(
                        "/a-very-long-unknown-command-with-many-characters-for-feedback-wrapping"
                            .into(),
                    ));
                    for _ in 0..3 {
                        state
                            .delivery
                            .pending_inputs
                            .enqueue("queued follow-up question".into())
                            .unwrap();
                    }
                }
                if scenario == "feedback" {
                    state.report_input_feedback(super::ComposerFeedback::UnknownCommand(
                        "/missing".into(),
                    ));
                } else if scenario == "running" {
                    state.running = true;
                } else if scenario == "popup" {
                    state.app_settings =
                        Some(super::settings_panel::SettingsPanel::new(true, language));
                }
                let draft = state.input.text.clone();
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                for _ in 0..2 {
                    terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                    assert_eq!(
                        state.input_region.bottom(),
                        height - expected_help,
                        "{language}/{scenario}"
                    );
                    assert_eq!(state.input.text, draft);
                    if scenario != "popup" {
                        let bottom = state.input_region.bottom() - 1;
                        let row_has_text = |y| {
                            (0..width).any(|x| {
                                !terminal.backend().buffer()[(x, y)]
                                    .symbol()
                                    .trim()
                                    .is_empty()
                            })
                        };
                        assert_eq!(
                            row_has_text(bottom),
                            has_hint,
                            "{language}/{scenario} bottom"
                        );
                        assert!(row_has_text(bottom + 1), "{language}/{scenario} gap");
                    }
                }
            }
        }
    }

    #[test]
    fn overflowing_input_reports_visible_rows_without_changing_draft() {
        let mut state = state();
        let draft = "第一行\n第二行\n第三行\n第四行\n第五行\n第六行\n第七行";
        state.handle_event(Event::Paste(draft.to_owned()));
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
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
    fn composer_status_combines_project_model_and_capacity_without_header() {
        use unicode_width::UnicodeWidthStr;
        for (width, height) in [(100, 30), (40, 15), (24, 9), (12, 9)] {
            let mut state = state();
            state.locale = clew::i18n::LocaleSnapshot::new("en").unwrap();
            state.model_presentation = Some(crate::app_config::ModelPresentation {
                name: "deepseek-flash".to_owned(),
                reasoning: clew::ReasoningPolicy::Enabled {
                    effort: Some("high".to_owned()),
                },
            });

            state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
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
            assert!(!row(0).contains("Clew"));
            let status = row(state.input_region.y - 1);
            assert!(
                !status.contains("Context")
                    && !status.contains("vendor")
                    && !status.contains("SDK")
            );
            if width == 100 {
                assert!(status.contains("deepseek-flash") && status.contains("Reasoning high"));
                assert!(status.contains("18.4K / 936.0K") && status.contains("2.0%"));
                assert!(status.contains(super::window_title::project_name(&state.repository_root)));
            } else if width >= 24 {
                assert!(status.contains('%'), "{width}: {status}");
            }
        }
    }

    #[test]
    fn request_retry_compaction_and_cancel_keep_authoritative_phase() {
        use clew::{ModelErrorKind, TraceEvent};
        let mut state = state();
        state.begin_turn("question".to_owned());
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
                    reason: clew::CompactionFailureReason::RequestFailed,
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
            kind: clew::TurnFailureKind::History,
        });
        assert!(rendered_activity(&mut state, 40).contains("本轮失败"));
        state.observe_cancellation(&cancellation);
        state
            .activity
            .observe(&TraceEvent::ModelWaitThresholdReached {
                threshold_millis: 100,
            });
        assert_eq!(state.activity.summary(&state.locale), "本轮失败");
        state.begin_turn("next".to_owned());
        state.observe_cancellation(&TurnCancellation::new());
        assert!(!state.activity.cancellation_requested);
        assert_eq!(state.activity.summary(&state.locale), "运行中");
        assert!(matches!(
            TuiState::new(metadata()).activity.phase,
            super::RunPhase::Idle
        ));
    }

    #[tokio::test]
    async fn tool_count_uses_started_calls_and_tool_failure_is_not_turn_failure() {
        use clew::*;
        struct Model(bool);
        impl clew::Model for Model {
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
                assert_eq!(state.activity.summary(&state.locale), "正在处理结果");
            }
        }
        assert_eq!(state.activity.summary(&state.locale), "已完成");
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
        assert!(rendered_activity(&mut state, 40).contains(&state.activity.summary(&state.locale)));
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
        assert!(state.activity.summary(&state.locale).starts_with("取消中"));
        state.activity.observe(&TraceEvent::ToolStarted {
            call_id: starts[0],
            tool_name: "late".to_owned(),
        });
        state.activity.observe(&TraceEvent::TurnCancelled);
        assert_eq!(state.activity.summary(&state.locale), "已取消");
        assert!(state.activity.executing.is_empty());
        state.activity.observe(&TraceEvent::ToolStarted {
            call_id: starts[1],
            tool_name: "late".to_owned(),
        });
        assert!(state.activity.executing.is_empty());
        state.finish_turn(Err(TurnError::Cancelled));
        assert_eq!(state.activity.summary(&state.locale), "已取消");
    }

    #[tokio::test]
    async fn model_request_fact_is_visible_with_observation_hidden() {
        struct Model;
        impl clew::Model for Model {
            async fn sample(
                &mut self,
                _: clew::ModelRequest,
            ) -> Result<clew::ModelResponse, clew::ModelError> {
                Ok(clew::ModelResponse::final_text("answer"))
            }
        }
        let mut agent = clew::Agent::new(
            Model,
            clew::AgentLimits::new(1, 1_000_000).unwrap(),
            clew::SessionIdentity::new("thread", "session").unwrap(),
        );
        agent.run_turn("question").await.unwrap();
        let mut state = state();
        state.begin_turn("question".to_owned());
        for record in agent.trace_records() {
            state.observe(clew::RunObservation::Trace(record.clone()));
            if matches!(record.event(), clew::TraceEvent::ModelRequested { .. }) {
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
                .unbounded_send(clew::RunObservation::Trace(record.clone()))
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
        assert_eq!(batched.activity.summary(&batched.locale), "正在思考中");
        // Yield point between bounded batches: input/cancellation remains actionable.
        let cancellation = TurnCancellation::new();
        cancellation.cancel();
        batched.observe_cancellation(&cancellation);
        assert_eq!(batched.activity.summary(&batched.locale), "取消中");
        super::drain_ready_observations(&mut batched, &mut receiver, 128);
        assert_eq!(batched.activity.summary(&batched.locale), "已完成");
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
    fn concise_status_preserves_phase_without_diagnostic_details() {
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.activity.phase = super::RunPhase::Tools;
        for count in [0, 2] {
            state.activity.executing = (0..count).collect();
            assert_eq!(
                state.activity.summary(&state.locale),
                if count == 0 {
                    "正在处理结果"
                } else {
                    "工具执行中"
                }
            );
            assert!(
                rendered_activity(&mut state, 40).contains(&state.activity.summary(&state.locale))
            );
        }
        state
            .activity
            .observe(&clew::TraceEvent::ModelRetryScheduled {
                failed_attempt: 1,
                kind: clew::ModelErrorKind::RateLimited,
                delay_millis: 1000,
            });
        assert_eq!(state.activity.summary(&state.locale), "等待重试");
        assert!(!rendered_activity(&mut state, 150).contains("1000ms"));
        state
            .activity
            .observe(&clew::TraceEvent::ModelRequested { history_len: 3 });
        assert_eq!(state.activity.summary(&state.locale), "正在思考中");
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
            usage: Default::default(),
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
        state.finish_turn(Err(clew::TurnError::Cancelled));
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
        impl clew::Model for Model {
            async fn sample(
                &mut self,
                _: clew::ModelRequest,
            ) -> Result<clew::ModelResponse, clew::ModelError> {
                Ok(clew::ModelResponse::final_text("**canonical final**"))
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
        let mut agent = clew::Agent::new(
            Model,
            clew::AgentLimits::new(1, 1_000_000).unwrap(),
            clew::SessionIdentity::new("thread", "session").unwrap(),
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
    fn message_markers_keep_source_positions_and_column_budget() {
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
        assert_eq!(lines[1].text, "中文输入与");
        assert_eq!(lines[1].position.byte, "You\n".len());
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
                state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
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
            ("polish-input", 80, 30),
            ("polish-sessions", 100, 32),
            ("polish-sessions-empty", 60, 24),
            ("p10-syntax-wide", 100, 36),
            ("p10-syntax-narrow", 40, 36),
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
                reasoning: clew::ReasoningPolicy::Enabled {
                    effort: Some("high".to_owned()),
                },
            });
            state.repository_root = "D:/Program/AgentLab/fixture-rust-sample".to_owned();

            state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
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
            } else {
                state.thread_id = "new".to_owned();
                state.session_id = "not-started".to_owned();

                state.context_gauge = None;
                if name == "empty" {
                    state.model_presentation = None;
                }
            }
            if name == "running" {
                state.running = true;

                state
                    .activity
                    .observe(&clew::TraceEvent::ModelRequested { history_len: 2 });
            }
            if name == "failure" {
                state.activity.observe(&clew::TraceEvent::TurnFailed {
                    kind: clew::TurnFailureKind::Model,
                });
                state
                    .conversation
                    .push("Error\nmodel failed: RequestTimeout".to_owned());
            }
            if name == "narrow-warning" {
                state.activity.observe(&clew::TraceEvent::TurnFailed {
                    kind: clew::TurnFailureKind::Compaction,
                });
                state.context_gauge.as_mut().unwrap().phase = ContextGaugePhase::CompactionFailed;
            }
            if name.starts_with("multiline-") {
                state.handle_event(Event::Paste("请检查下面的调用路径，说明入口与错误处理：\n\n入口 main → 初始化配置 → 运行任务\n这里有中文、emoji 🚀 与长行软换行需要一起验证。\n\n最后，请给出修改建议。".to_owned()));
            }
            if name != "empty" && name != "running" && name != "failure" && name != "narrow-warning"
            {
                state.activity.observe(&clew::TraceEvent::TurnCompleted);
            }
            if name.starts_with("recovery-") {
                state = TuiState::new(recovered_tool_metadata());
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
                    state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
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
                    state
                        .conversation
                        .push("You\n介绍模块职责与调用入口。".to_owned());
                    state.conversation.push("Agent\n## 模块与职责\n\n| 模块 | 职责 | 状态 |\n| :--- | :--- | ---: |\n| `src/main.rs` | 应用入口与配置 | 已完成 |\n| `src/agent` | 执行任务与恢复会话 | 已完成 |\n| `src/tui.rs` | 终端展示与阅读 | 优化中 |\n\n### 入口示例\n\n```rust\n  fn main() {\n      let config = load_config();\n\n      run(config);\n  }\n```\n\n更多细节见 [文档](https://example.test/docs)。".to_owned());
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
                                detail: Default::default(),
                                search_text: String::new(),
                                available: true,
                                current: true,
                            },
                            SessionListItem {
                                path: "fixture-old.jsonl".into(),
                                label: "2026-10-06 11:30 · 模块职责 · 6 条消息".to_owned(),
                                detail: Default::default(),
                                search_text: String::new(),
                                available: true,
                                current: false,
                            },
                            SessionListItem {
                                path: "fixture-invalid.jsonl".into(),
                                label: "历史记录读取失败".to_owned(),
                                detail: Default::default(),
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

    pub(super) fn metadata() -> TuiMetadata {
        TuiMetadata {
            access_context: Default::default(),
            thread_id: "thread".to_owned(),
            session_id: "session".to_owned(),
            repository_root: "repo".to_owned(),
            model_presentation: Some(crate::app_config::ModelPresentation {
                name: "test-model".to_owned(),
                reasoning: clew::ReasoningPolicy::Off,
            }),
            model_profiles: Vec::new(),
            user_images_supported: None,
            restored_session: None,
            recovery_events: Vec::new(),
            instruction_notice: None,
            initial_question: None,
        }
    }

    #[test]
    fn instruction_sources_notice_is_visible_without_becoming_conversation_history() {
        let mut metadata = metadata();
        metadata.instruction_notice = Some(
            clew::i18n::messages::runtime_project_instructions_truncated(
                "src/AGENTS.override.md".to_owned(),
            )
            .into(),
        );
        let state = TuiState::new(metadata);
        let text = rendered_conversation(&state);
        assert!(text.contains("32"), "{text}");
        assert!(text.contains("src/AGENTS.override.md"), "{text}");
        assert!(!state.has_conversation_history);
    }

    #[test]
    fn cancelled_turn_is_not_failed_and_clears_compacting_phase() {
        let mut state = state();
        state.begin_turn("question".to_owned());
        state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
            tokens: 80,
            input_capacity_tokens: 100,
            threshold_tokens: 75,
            source: ContextTokenSource::Estimated,
        });
        state.context_gauge.as_mut().unwrap().phase = ContextGaugePhase::Compacting;
        state.finish_turn(Err(clew::TurnError::Cancelled));
        assert!(matches!(state.activity.phase, super::RunPhase::Cancelled));
        assert!(!state.conversation.last().unwrap().starts_with("Error"));
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::AtThreshold
        );
    }

    #[test]
    fn clicks_respect_modals_and_new_press_clears_old_drag_capture() {
        let mut state = state();
        render_at(&mut state, 140, 30);
        state.scroll_drag = Some(test_drag());
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 3,
            row: state.input_region.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(state.scroll_drag, None);
        state.open_sessions(Vec::new());
        let timeline = state.regions.conversation;
        state.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: timeline.x + 2,
            row: timeline.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        state.running = true;
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            UiAction::Exit
        ));
    }

    #[test]
    fn ordinary_width_has_full_conversation_and_no_hidden_tab_target() {
        let mut state = state();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        assert_eq!(state.regions.conversation.width, 100);
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    }

    fn render_at(state: &mut TuiState, width: u16, height: u16) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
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
        state.sessions = None;
        state.scroll_drag = Some(test_drag());
        state.handle_event(Event::Resize(140, 30));
        assert_eq!(state.scroll_drag, None);
        state.scroll_drag = Some(test_drag());
        state.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        assert_eq!(state.scroll_drag, None);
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
        assert_eq!(state.input_region.bottom(), 28);
        assert!(buffer[(2, 28)].symbol() == "E");
        assert_eq!(buffer[(2, 29)].symbol(), " ");
        assert_eq!(buffer[(0, 1)].symbol(), " ");
    }

    #[test]
    fn help_spacing_and_complete_key_hints_adapt_to_size_and_state() {
        for width in [12, 24, 40, 60, 100, 150] {
            for height in [9, 12, 16, 30] {
                {
                    let mut state = state();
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
                    assert!(text.contains("Enter"), "{width}x{height}: {text}");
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
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                if width >= 12 && height >= 9 {
                    let help_rows = if height >= 16 {
                        2
                    } else {
                        super::help_height(height)
                    };
                    assert_eq!(
                        state.input_region,
                        Rect::new(0, height - 3 - help_rows, width, 3)
                    );
                    assert_eq!(
                        terminal.backend().buffer()[(2, height - 2 - help_rows)].symbol(),
                        ">"
                    );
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
        reader.acknowledge(true);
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
        state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
            tokens: 100_000,
            input_capacity_tokens: 936_000,
            threshold_tokens: 800_000,
            source: clew::ContextTokenSource::Estimated,
        });
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::Normal
        );

        state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
            tokens: 650_000,
            input_capacity_tokens: 936_000,
            threshold_tokens: 800_000,
            source: clew::ContextTokenSource::Hybrid,
        });
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::Approaching
        );

        state.observe_context(&clew::TraceEvent::CompactionStarted {
            history_entries: 12,
            before_tokens: Some(810_000),
            before_bytes: 2_000_000,
        });
        assert_eq!(
            state.context_gauge.unwrap().phase,
            ContextGaugePhase::Compacting
        );

        state.observe_context(&clew::TraceEvent::CompactionSucceeded {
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
        assert_eq!(gauge.source, clew::ContextTokenSource::Estimated);
    }

    #[test]
    fn composer_status_renders_context_capacity_and_percentage() {
        let mut state = state();
        state.locale = clew::i18n::LocaleSnapshot::new("en").unwrap();
        state.observe_context(&clew::TraceEvent::ContextTokensMeasured {
            tokens: 650_000,
            input_capacity_tokens: 936_000,
            threshold_tokens: 800_000,
            source: clew::ContextTokenSource::Hybrid,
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
        assert!(rendered.contains("650.0K / 936.0K"));
        assert!(!rendered.contains("Context"));
        assert!(rendered.contains("69.4%"));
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
        assert_eq!(state.conversation_scroll.offset(), 22);
        assert!(!state.conversation_scroll.follows_tail());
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
        };
        state.conversation_scroll.set_dimensions(40, 10);
        state.conversation_scroll.jump_to_end();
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
        assert_eq!(state.conversation_scroll.offset(), 27);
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
    fn conversation_content_geometry_matches_wrapping_and_drawing_at_an_offset() {
        let mut state = state();
        state.conversation.push("abcdefghijk".into());
        let area = Rect::new(5, 3, 12, 6);
        let mut terminal = Terminal::new(TestBackend::new(24, 12)).unwrap();
        terminal
            .draw(|frame| draw_body(frame, area, &mut state))
            .unwrap();
        assert_eq!(state.regions.conversation_content(), Rect::new(7, 4, 8, 4));
        assert_eq!(state.conversation_layout.width, 8);
        assert_eq!(state.conversation_scroll.viewport_lines, 4);
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(7, 4)].symbol(), "a");
        assert_eq!(buffer[(14, 4)].symbol(), "h");
        assert_eq!(buffer[(7, 5)].symbol(), "i");
        for (x, y) in [(6, 4), (15, 4), (7, 3), (7, 8)] {
            assert_eq!(buffer[(x, y)].symbol(), " ");
        }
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
    fn restored_normal_tool_summaries_do_not_clutter_conversation() {
        let mut metadata = TuiMetadata {
            access_context: Default::default(),
            thread_id: "thread".to_owned(),
            session_id: "new-session".to_owned(),
            repository_root: "repo".to_owned(),
            model_presentation: Some(crate::app_config::ModelPresentation {
                name: "test-model".to_owned(),
                reasoning: clew::ReasoningPolicy::Off,
            }),
            model_profiles: Vec::new(),
            user_images_supported: None,
            restored_session: None,
            recovery_events: Vec::new(),
            instruction_notice: None,
            initial_question: None,
        };
        metadata.restored_session = Some(RestoredSessionView {
            usage: Default::default(),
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
        let text = rendered_conversation(&state);
        assert!(!text.contains("Recovered tool activity"));
        assert!(!text.contains("Recovered tool output"));
        assert!(text.contains("question") && text.contains("answer"));
        assert!(text.contains("结果未知") && text.contains("会话已中断"));
    }

    fn recovered_tool_metadata() -> TuiMetadata {
        let mut metadata = metadata();
        let tool = |session: &str, name: &str, output: &str, sequence, unknown| {
            RestoredConversationEntry::ToolCall(clew::ThreadToolCall {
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
                approval: None,
            })
        };
        metadata.restored_session = Some(RestoredSessionView {
            usage: Default::default(),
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
        metadata.recovery_events = vec![clew::ThreadRecoveryEvent::InterruptedRecorded {
            interrupted_session_id: "old-two".to_owned(),
            interrupted_turn_id: 1,
        }];
        metadata
    }

    #[test]
    fn restored_view_preserves_exception_markers_and_hides_bodies_until_expanded() {
        let mut state = TuiState::new(recovered_tool_metadata());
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
        let conversation = rendered_conversation(&state)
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
            "结果未知",
            "会话已中断",
            "not delivered",
            "session",
        ] {
            assert!(conversation.contains(marker), "missing {marker}");
        }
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
        assert!(matches!(state.open_models(), UiAction::Continue));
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
                .as_ref()
                .map(|text| state.locale.text(text))
                .as_deref()
                .unwrap()
                .contains("missing API key")
        );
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
                            .as_ref()
                            .map(|text| state.locale.text(text))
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
        state.open_models();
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
        state.conversation_scroll.follow_tail = false;
        state.conversation_scroll.offset = 17;
        state.conversation_layout.anchor = Some(super::ConversationPosition {
            entry: 0,
            part: 0,
            field: 0,
            byte: 3,
        });
        state.conversation.tools.insert(
            ("old-session".into(), 1),
            ToolDetail {
                output: Some("old output".into()),
                ..Default::default()
            },
        );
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
            state.open_models();
            state.models.as_mut().unwrap().selected = selected;
            assert!(
                matches!(state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::SwitchModel(name) if name == profile)
            );
            preferences.model_switch_view = Some(Box::new(state));
            let mut fresh = metadata();
            fresh.session_id = session.into();
            fresh.model_profiles = model_items();
            for item in &mut fresh.model_profiles {
                item.current = item.profile_name == profile;
            }

            state = TuiState::with_preferences(fresh, &mut preferences);
            assert_eq!(state.session_id, session);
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
            assert_eq!(
                state
                    .conversation
                    .tools
                    .get(&("old-session".into(), 1))
                    .unwrap()
                    .output
                    .as_deref(),
                Some("old output")
            );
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
    fn usage_command_is_local_and_does_not_start_a_turn() {
        let mut state = state();
        state.input = "/usage".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.active_group.is_none());
        assert!(!state.running);
        assert!(state.input.text.is_empty());
        assert_eq!(state.public_feedback(), "尚无模型请求");
    }

    #[test]
    fn usage_command_is_allowed_while_running_and_queues_its_notice() {
        let mut state = state();
        state.running = true;
        state.input = "/usage".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert_eq!(state.pending_notices.len(), 1);
        assert!(state.public_feedback().is_empty());
    }

    fn usage_text(locale: &str, samples: &[(u64, Option<u64>, Option<u64>, u64)]) -> String {
        let mut state = TuiState::new(metadata());
        state.locale = clew::i18n::LocaleSnapshot::new(locale).unwrap();
        for &(input_tokens, cached_input_tokens, cache_write_input_tokens, output_tokens) in samples
        {
            state.observe_context(&clew::TraceEvent::ModelUsageMeasured {
                context: None,
                ordinary: true,
                model: None,
                input_tokens,
                cached_input_tokens,
                cache_write_input_tokens,
                output_tokens,
            });
        }
        state.input = "/usage".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        state.public_feedback()
    }

    #[test]
    fn restored_usage_keeps_last_model_and_extends_totals_once() {
        use clew::usage::{UsageModelIdentity, UsageSample, UsageSnapshot};
        let mut saved = UsageSnapshot::default();
        saved.record(UsageSample {
            context: None,
            model: Some(UsageModelIdentity {
                service: "first-service".into(),
                model: "previous-model".into(),
            }),
            input_tokens: 100,
            cached_input_tokens: Some(40),
            cache_write_input_tokens: None,
            output_tokens: 10,
        });
        for _ in 0..2 {
            let mut metadata = metadata();
            metadata.restored_session = Some(RestoredSessionView {
                history_entries: 0,
                conversation: Vec::new(),
                context: None,
                usage: saved.clone(),
            });
            let state = TuiState::new(metadata);
            assert_eq!(state.usage, saved);
            let notice = state.locale.text(&state.usage_notice());
            assert!(notice.contains("previous-model"));
            assert!(!notice.contains("test-model"));
        }
        let mut metadata = metadata();
        metadata.restored_session = Some(RestoredSessionView {
            history_entries: 0,
            conversation: Vec::new(),
            context: None,
            usage: saved,
        });
        let mut state = TuiState::new(metadata);
        state.observe_context(&clew::TraceEvent::ModelUsageMeasured {
            context: None,
            ordinary: true,
            model: Some(UsageModelIdentity {
                service: "second-service".into(),
                model: "new-model".into(),
            }),
            input_tokens: 200,
            cached_input_tokens: Some(100),
            cache_write_input_tokens: Some(10),
            output_tokens: 20,
        });
        assert_eq!(state.usage.requests, 2);
        assert_eq!(state.usage.input_tokens, 300);
        assert_eq!(state.usage.output_tokens, 30);
        let notice = state.locale.text(&state.usage_notice());
        assert!(notice.contains("new-model"));
        assert!(notice.contains("46.7%"));
    }

    #[test]
    fn model_switch_uses_restored_usage_instead_of_the_previous_view() {
        use clew::usage::{UsageSample, UsageSnapshot};
        let sample = |input_tokens| UsageSample {
            context: None,
            model: None,
            input_tokens,
            cached_input_tokens: Some(0),
            cache_write_input_tokens: None,
            output_tokens: 1,
        };
        let mut old = state();
        old.usage.record(sample(999));
        let mut saved = UsageSnapshot::default();
        saved.record(sample(100));
        let mut metadata = metadata();
        metadata.restored_session = Some(RestoredSessionView {
            history_entries: 0,
            conversation: Vec::new(),
            context: None,
            usage: saved.clone(),
        });
        let mut preferences = super::TuiPreferences {
            model_switch_view: Some(Box::new(old)),
            ..Default::default()
        };
        let state = TuiState::with_preferences(metadata, &mut preferences);
        assert_eq!(state.usage, saved);
    }

    #[test]
    fn restored_incomplete_usage_is_localized_even_without_samples() {
        for (language, marker) in [
            ("en", "History usage is incomplete"),
            ("zh-Hans", "历史统计不完整"),
            ("zh-Hant", "歷史統計不完整"),
        ] {
            let mut state = state();
            state.locale = clew::i18n::LocaleSnapshot::new(language).unwrap();
            state.usage.history_incomplete = true;
            assert!(state.locale.text(&state.usage_notice()).contains(marker));
            state.observe_context(&clew::TraceEvent::ModelUsageMeasured {
                context: None,
                ordinary: true,
                model: None,
                input_tokens: 100,
                cached_input_tokens: None,
                cache_write_input_tokens: Some(0),
                output_tokens: 10,
            });
            let notice = state.locale.text(&state.usage_notice());
            assert!(notice.contains(marker));
            assert!(!notice.contains('%'));
        }
    }

    #[test]
    fn usage_health_uses_real_notice_with_all_rows_and_localized_unknowns() {
        for locale in ["en", "zh-Hans", "zh-Hant"] {
            let mut state = TuiState::new(metadata());
            state.locale = clew::i18n::LocaleSnapshot::new(locale).unwrap();
            for index in 0..40 {
                state.observe_context(&clew::TraceEvent::ModelUsageMeasured {
                    model: None,
                    input_tokens: 100,
                    cached_input_tokens: if index == 39 { None } else { Some(50) },
                    cache_write_input_tokens: Some(0),
                    output_tokens: 10,
                    ordinary: true,
                    context: Some(clew::usage::ContextObservation {
                        estimate: clew::usage::ContextEstimate {
                            rules: 10,
                            tools: 20,
                            images: 30,
                            history: 40,
                        },
                        prefix: clew::usage::PrefixFingerprints {
                            rules: "digest".into(),
                            tools: "digest".into(),
                            skills: "digest".into(),
                            route: None,
                            checkpoint: "digest".into(),
                        },
                        changes: Some(vec![clew::usage::PrefixChange::Tools]),
                    }),
                });
            }
            let text = state.locale.text(&state.usage_notice());
            assert_eq!(state.usage.recent.len(), 32);
            assert!(text.contains("10.0%") && text.contains("40.0%"));
            assert!(text.contains(&state.locale.format(&messages::ui_usage_unreported())));
            assert!(text.contains(&state.locale.format(&messages::ui_usage_prefix_tools())));
            assert!(!text.contains("digest"));
            if locale == "en" {
                assert!(text.contains("1: hit 50.0%"));
                assert!(text.contains("billed input 100"));
            }
        }
    }

    #[test]
    fn usage_trend_omits_missing_cache_write_but_keeps_reported_zero_and_read_unknown() {
        for (locale, write, unreported) in [
            ("en", " · write ", "not reported"),
            ("zh-Hans", " · 写 ", "未报告"),
            ("zh-Hant", " · 寫 ", "未回報"),
        ] {
            let notice = usage_text(
                locale,
                &[
                    (100, Some(50), None, 10),
                    (100, None, Some(0), 10),
                    (100, Some(50), Some(15), 10),
                ],
            );
            let rows: Vec<_> = notice.lines().skip(3).take(3).collect();
            assert_eq!(rows.len(), 3);
            assert!(
                !rows[0].contains(write) && !rows[0].contains(unreported),
                "{locale}: {}",
                rows[0]
            );
            assert!(
                rows[1].contains(&format!("{write}0")) && rows[1].contains(unreported),
                "{locale}: {}",
                rows[1]
            );
            assert!(
                rows[2].contains(&format!("{write}15")),
                "{locale}: {}",
                rows[2]
            );
        }
    }

    #[test]
    fn usage_notice_labels_conversation_totals() {
        assert!(usage_text("zh-Hans", &[(100, Some(40), None, 10)]).contains("本对话累计"));
    }

    #[test]
    fn usage_notice_renders_totals_last_request_unknown_and_anomaly_in_three_locales() {
        // This regression guards the unchanged cumulative/last formulas;
        // trends have their own per-sample assertions above.
        let summary_text = |locale: &str, samples: &[(u64, Option<u64>, Option<u64>, u64)]| {
            usage_text(locale, samples)
                .lines()
                .take(2)
                .collect::<Vec<_>>()
                .join("\n")
        };
        for (
            locale,
            unreported,
            anomaly,
            no_sample,
            main_thread,
            diagnostic,
            billed_denominator,
            cache_write_label,
        ) in [
            (
                "en",
                "not reported",
                "invalid data",
                "No model requests yet",
                "main thread",
                "diagnostic",
                "billed input",
                "cache write",
            ),
            (
                "zh-Hans",
                "未报告",
                "数据异常",
                "尚无模型请求",
                "主线程",
                "诊断",
                "按计费输入",
                "缓存写入",
            ),
            (
                "zh-Hant",
                "未回報",
                "資料異常",
                "尚無模型請求",
                "主執行緒",
                "診斷",
                "依計費輸入",
                "快取寫入",
            ),
        ] {
            assert_eq!(summary_text(locale, &[]), no_sample);

            let known = summary_text(locale, &[(100, Some(40), None, 10)]);
            assert!(known.contains("test-model"), "{locale}: {known}");
            assert!(known.contains(main_thread), "{locale}: {known}");
            assert!(known.contains(diagnostic), "{locale}: {known}");
            assert!(known.contains(billed_denominator), "{locale}: {known}");
            assert_eq!(known.matches("40.0%").count(), 2, "{locale}: {known}");
            assert!(known.contains("100"), "{locale}: {known}");
            assert!(!known.contains(cache_write_label), "{locale}: {known}");

            let with_write = summary_text(locale, &[(100, Some(40), Some(10), 5)]);
            assert!(
                with_write.contains(&format!("{cache_write_label} 10")),
                "{locale}: {with_write}"
            );
            assert_eq!(
                with_write.matches("40.0%").count(),
                2,
                "{locale}: {with_write}"
            );

            let zero_write = summary_text(locale, &[(100, Some(40), Some(0), 5)]);
            assert!(
                !zero_write.contains(cache_write_label),
                "{locale}: {zero_write}"
            );

            let mixed = summary_text(locale, &[(100, Some(40), None, 10), (50, None, None, 5)]);
            assert_eq!(mixed.matches(unreported).count(), 2, "{locale}: {mixed}");
            assert!(mixed.contains("150"), "{locale}: {mixed}");
            assert!(!mixed.contains('%'), "{locale}: {mixed}");

            // Missing cache-write is zero and must not block the session ratio.
            let missing_write = summary_text(
                locale,
                &[(100, Some(40), None, 10), (50, Some(10), None, 5)],
            );
            assert!(missing_write.contains("33.3%"), "{locale}: {missing_write}");
            assert!(
                !missing_write.contains(unreported),
                "{locale}: {missing_write}"
            );

            let anomalous = summary_text(locale, &[(10, Some(20), None, 5)]);
            assert!(anomalous.contains(anomaly), "{locale}: {anomalous}");
            assert!(!anomalous.contains('%'), "{locale}: {anomalous}");

            let zero_input = summary_text(locale, &[(0, Some(0), None, 0)]);
            assert!(!zero_input.contains('%'), "{locale}: {zero_input}");
        }
    }

    #[test]
    fn billed_input_ratio_uses_cache_read_write_and_clamps_uncached_input() {
        assert_eq!(billed_input_tokens(100, Some(40), Some(10)), 100);
        assert_eq!(billed_input_tokens(100, Some(40), None), 100);
        assert_eq!(billed_input_tokens(100, None, Some(10)), 100);
        // Cache portions that exceed provider input are clamped to zero uncached
        // input; the billed denominator is their sum.
        assert_eq!(billed_input_tokens(100, Some(40), Some(80)), 120);
        assert_eq!(billed_input_tokens(0, Some(0), None), 0);

        assert_eq!(usage_ratio(100, Some(40), None), Text::from("40.0%"));
        assert_eq!(usage_ratio(100, Some(40), Some(10)), Text::from("40.0%"));
        assert_eq!(
            usage_ratio(100, Some(40), Some(80)),
            messages::ui_usage_anomaly().into()
        );
        assert_eq!(
            usage_ratio(100, None, None),
            messages::ui_usage_unreported().into()
        );
        assert_eq!(
            usage_ratio(100, Some(120), None),
            messages::ui_usage_anomaly().into()
        );
        assert_eq!(usage_ratio(0, Some(0), None), Text::from("none"));
    }

    #[tokio::test]
    async fn session_usage_excludes_compaction_and_child_sessions() {
        use clew::*;

        struct UsageModel(std::collections::VecDeque<Result<ModelSample, ModelError>>);
        impl Model for UsageModel {
            async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
                panic!("usage is sampled through sample_with_usage")
            }
            async fn sample_with_usage(
                &mut self,
                _: ModelRequest,
            ) -> Result<ModelSample, ModelError> {
                self.0.pop_front().expect("the test model has a sample")
            }
        }

        let main = UsageModel(std::collections::VecDeque::from([
            Ok(ModelSample::new(
                ModelResponse::tool_calls([ToolCallIntent::new(
                    ProviderCallId::new("call-1"),
                    "echo",
                    "{}",
                )])
                .unwrap(),
                Some(TokenUsage::with_cached_and_write(100, Some(40), None, 5)),
            )),
            Ok(ModelSample::new(
                ModelResponse::final_text("answer"),
                Some(TokenUsage::with_cached_and_write(
                    200,
                    Some(100),
                    Some(10),
                    20,
                )),
            )),
        ]));
        struct SummaryModel;
        impl Model for SummaryModel {
            async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
                Ok(ModelResponse::final_text("summary"))
            }
        }
        let compactor = ModelCompactor::new(SummaryModel);
        let repository_root =
            std::env::temp_dir().join(crate::new_runtime_id("tui-usage-repository"));
        let store_root = std::env::temp_dir().join(crate::new_runtime_id("tui-usage-store"));
        std::fs::create_dir_all(&repository_root).unwrap();
        std::fs::create_dir_all(&store_root).unwrap();
        let repository = RepositoryBinding::new(&repository_root).unwrap();
        let store_path = store_root.join("thread.jsonl");
        let store = JsonlThreadStore::create(&store_path, "main-thread", &repository).unwrap();
        let mut main_agent = Agent::with_tool_executor(
            main,
            ScriptedTool::respond_with(ToolResult::success("tool output")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("main-thread", "main-session").unwrap(),
        )
        .with_auto_compactor(compactor, 1)
        .unwrap()
        .with_thread_store(store)
        .unwrap();
        assert_eq!(
            main_agent.run_turn("question").await.unwrap().content(),
            "answer"
        );

        let mut child_agent = Agent::new(
            UsageModel(std::collections::VecDeque::from([Ok(ModelSample::new(
                ModelResponse::final_text("child answer"),
                Some(TokenUsage::with_cached_and_write(
                    1000,
                    Some(0),
                    Some(0),
                    100,
                )),
            ))])),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("main-thread", "child-session").unwrap(),
        );
        assert_eq!(
            child_agent
                .run_turn("child question")
                .await
                .unwrap()
                .content(),
            "child answer"
        );

        let mut state = state();
        state.session_id = "main-session".to_owned();
        for record in main_agent.trace_records() {
            state.observe(RunObservation::Trace(record.clone()));
        }
        for record in child_agent.trace_records() {
            state.observe(RunObservation::Trace(record.clone()));
        }

        // Only the two main samples count. The compaction event itself is
        // excluded, and the child's 1000-token sample stays outside the
        // main-thread session.
        assert_eq!(state.usage.requests, 2);
        assert_eq!(state.usage.input_tokens, 300);
        assert_eq!(state.usage.output_tokens, 25);
        assert_eq!(state.usage.cache_write_input_tokens, 10);
        let notice = state.locale.text(&state.usage_notice());
        assert!(notice.contains("46.7%"), "{notice}");
        assert!(!notice.contains("1000"), "{notice}");
        assert!(!notice.contains("summary"), "{notice}");
        let _ = std::fs::remove_dir_all(&store_root);
        let _ = std::fs::remove_dir_all(&repository_root);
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
    fn last_message_edit_command_is_discoverable_and_local() {
        let mut view = state();
        view.managed_commands = true;
        view.input = "/edit".to_owned().into();
        assert!(
            view.slash_suggestions()
                .iter()
                .any(|command| command.name == "/edit")
        );
        for running in [false, true] {
            view.running = running;
            view.delivery.steering_enabled = true;
            view.input = "/edit".to_owned().into();
            let action = view.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            assert!(!matches!(action, UiAction::Submit(_)));
            assert!(
                view.input.text.is_empty(),
                "typed /edit must not become a message"
            );
            assert!(view.public_feedback().is_empty());
        }
    }

    #[test]
    fn fork_command_is_discoverable_and_does_not_turn_into_steer_or_queue() {
        let mut view = state();
        view.managed_commands = true;
        view.input = "/fork".to_owned().into();
        assert!(
            view.slash_suggestions()
                .iter()
                .any(|command| command.name == "/fork")
        );
        for command in ["/fork", "/fork history"] {
            view.running = true;
            view.delivery.steering_enabled = true;
            view.input = command.to_owned().into();
            let action = view.handle_local_command_with_queue(true);
            assert!(action.is_some());
            assert!(!matches!(action, Some(UiAction::Submit(_))));
            assert!(
                view.input.text.is_empty(),
                "local fork must consume the command, not reject busy"
            );
            assert!(view.public_feedback().is_empty());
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
            vec!["/sessions", "/settings", "/skills"]
        );
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        state.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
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
            vec![
                "/rewind",
                "/worktrees",
                "/agents",
                "/sessions",
                "/fork",
                "/edit",
                "/new",
                "/models",
                "/configure",
                "/settings",
                "/language",
                "/skills",
                "/mcp",
                "/memory",
                "/usage",
                "/policy",
                "/verify",
                "/hooks",
                "/permissions",
                "/compact"
            ]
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
        assert_eq!(state.slash_suggestions()[0].name, "/rewind");
        state.input = "/res".to_owned().into();
        assert_eq!(state.slash_suggestions()[0].name, "/sessions");
        state.input = "/permissions".to_owned().into();
        let permissions = state.slash_suggestions()[0];
        assert_eq!(permissions.name, "/permissions");
        for (language, expected) in [
            ("en", "Change this session's permission mode"),
            ("zh-Hans", "切换当前会话的权限模式"),
            ("zh-Hant", "切換目前對話的權限模式"),
        ] {
            assert_eq!(
                permissions.description_localized(
                    "/permissions",
                    &clew::i18n::LocaleSnapshot::new(language).unwrap()
                ),
                expected
            );
        }
        for width in [24, 40, 80] {
            for (input, selected, guidance) in [
                ("/", "/rewind", "选"),
                ("/n", "/new", "新"),
                ("/res", "/sessions", "查"),
            ] {
                state.input = input.to_owned().into();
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
                assert!(
                    rendered.contains(guidance),
                    "width={width}, input={input}: {rendered}"
                );
                assert!(rendered.contains(selected));
                assert!(!rendered.contains("open conversations"));
                assert!(matches!(
                    state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                    UiAction::Continue
                ));
                assert_eq!(state.input.text, selected);
            }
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
            detail: Default::default(),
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
        let repository = clew::RepositoryBinding::new(root.join("repository")).unwrap();
        let catalog = ConversationCatalog::at(root.join("data"), repository).unwrap();
        let store = catalog.create("test").unwrap();
        let path = store.path().to_owned();
        std::fs::create_dir(path.with_extension("title.json")).unwrap();
        let managed = ManagedTuiContext {
            policy_store: None,
            catalog,
            current_path: Some(path.clone()),
            model_management: None,
            collaboration: None,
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
                .locale
                .text(state.sessions.as_ref().unwrap().feedback.as_ref().unwrap())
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
            detail: Default::default(),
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
            detail: Default::default(),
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
            detail: Default::default(),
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
            detail: Default::default(),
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
                .as_ref()
                .map(|text| state.locale.text(text))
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
            detail: Default::default(),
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
                    detail: Default::default(),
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
                    detail: Default::default(),
                    search_text: String::new(),
                    available: true,
                    current: index == 0,
                })
                .collect::<Vec<_>>()
        };
        state.open_sessions(rows());
        state.sessions.as_mut().unwrap().move_selection(1);
        state.sessions.as_mut().unwrap().move_selection(1);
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
                detail: Default::default(),
                search_text: "other topic".into(),
                available: true,
                current: true,
            },
            SessionListItem {
                path: "second.jsonl".into(),
                label: "你好".into(),
                detail: Default::default(),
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
            detail: Default::default(),
            search_text: "会话".into(),
            available: true,
            current,
        };
        old.open_sessions(vec![row("old", true), row("next", false)]);
        old.handle_event(Event::Paste("会话".to_owned()));
        let mut preferences = super::TuiPreferences {
            session_list_view: Some(super::SavedSessionList::Conversation(Box::new(old))),
            ..Default::default()
        };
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
            detail: Default::default(),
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
    fn scoped_feedback_unknown_command_keeps_draft_and_remains_readable() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/not-a-command".to_owned().into();
        state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(state.input.text, "/not-a-command");
        assert!(rendered_activity(&mut state, 100).contains("未知命令"));
        assert!(state.public_feedback().contains("/not-a-command"));
        state.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
    }

    #[test]
    fn slash_paths_and_explicit_literal_input_submit_as_text() {
        for (input, expected) in [
            (
                "/D:/Program/AgentLab/Clew/docs/guides/subagent-testing.md 请介绍",
                "/D:/Program/AgentLab/Clew/docs/guides/subagent-testing.md 请介绍",
            ),
            (
                "/Users/example/project/src/main.rs",
                "/Users/example/project/src/main.rs",
            ),
            ("/docs/测试.md 请解释", "/docs/测试.md 请解释"),
            ("/models/example 请解释", "/models/example 请解释"),
            (" /models", " /models"),
            (" /not-a-command", " /not-a-command"),
            (
                "/not-a-command\n这是普通多行内容",
                "/not-a-command\n这是普通多行内容",
            ),
        ] {
            let mut state = state();
            state.managed_commands = true;
            state.input = input.to_owned().into();
            assert!(state.slash_suggestions().is_empty());
            let action = state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            assert!(
                matches!(action, UiAction::Submit(text) if text == expected),
                "{input}"
            );
            assert!(state.input.text.is_empty());
        }
    }

    #[test]
    fn unknown_slash_command_reports_only_name_and_preserves_entire_draft() {
        let mut state = state();
        state.managed_commands = true;
        state.input = "/not-a-command 请检查 /docs/file.md".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert_eq!(state.input.text, "/not-a-command 请检查 /docs/file.md");
        assert!(state.public_feedback().contains("/not-a-command"));
        assert!(!state.public_feedback().contains("请检查"));
    }

    #[test]
    fn scoped_feedback_session_failure_survives_refresh_and_is_local() {
        let mut state = state();
        state.open_sessions(Vec::new());
        let mut preferences = super::TuiPreferences {
            session_list_view: Some(super::SavedSessionList::Conversation(Box::new(state))),
            ..Default::default()
        };
        preferences.session_operation_failed("删除失败：请稍后重试".into());
        let mut restored = TuiState::with_preferences(metadata(), &mut preferences);
        restored.refresh_session_items(Vec::new());
        assert!(rendered_activity(&mut restored, 100).contains("删除失败"));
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
        let mut preferences = super::TuiPreferences {
            session_list_view: Some(super::SavedSessionList::Conversation(Box::new(state))),
            ..Default::default()
        };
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
                .locale
                .text(
                    restored
                        .sessions
                        .as_ref()
                        .unwrap()
                        .feedback
                        .as_ref()
                        .unwrap()
                )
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
        state.open_models();
        assert!(state.models.is_none());
        assert!(state.management.is_none());
        assert!(state.model_access_notice.is_some());
        assert!(rendered_activity(&mut state, 100).contains("运行中无法切换模型"));
        state.finish_turn(Err(clew::TurnError::Cancelled));
        assert!(state.model_access_notice.is_none());
    }
    #[test]
    fn scoped_feedback_successful_model_switch_keeps_draft_and_error_history() {
        let mut state = model_state();
        state.input = "retry this question".to_owned().into();
        let question = match state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)) {
            UiAction::Submit(question) => question,
            _ => panic!("question must be offered for admission"),
        };
        let mut preferences = super::TuiPreferences {
            model_switch_view: Some(Box::new(state)),
            ..Default::default()
        };
        preferences.submission_failed(question, "missing credentials".into());
        let mut fresh = metadata();
        fresh.model_profiles = model_items();
        let mut rejected = TuiState::with_preferences(fresh, &mut preferences);
        assert!(rejected.public_feedback().contains("missing credentials"));
        rejected.open_models();
        rejected.models.as_mut().unwrap().selected = 1;
        assert!(matches!(
            rejected.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::SwitchModel(_)
        ));
        preferences.model_switch_view = Some(Box::new(rejected));
        let selected = metadata();
        let restored = TuiState::with_preferences(selected, &mut preferences);
        assert_eq!(restored.input.text, "retry this question");
        assert!(restored.public_feedback().contains("missing credentials"));
    }

    #[test]
    fn retired_model_and_settings_keys_do_not_open_pages_or_change_drafts() {
        let mut state = model_state();
        state.input.insert("keep this draft");
        for running in [false, true] {
            state.running = running;
            for key in [KeyCode::F(4), KeyCode::F(8)] {
                assert!(matches!(
                    state.handle_key(KeyEvent::new(key, KeyModifiers::NONE)),
                    UiAction::Continue
                ));
                assert!(state.models.is_none());
                assert!(state.management.is_none());
                assert!(state.app_settings.is_none());
                assert_eq!(state.input.text, "keep this draft");
            }
        }
    }

    #[test]
    fn retired_observation_keys_leave_conversation_and_draft_unchanged() {
        for width in [60, 160] {
            let mut state = state();
            state.input.insert("keep draft");
            render_at(&mut state, width, 30);
            assert_eq!(state.regions.conversation, state.body_area);
            for key in [KeyCode::F(2), KeyCode::F(3)] {
                state.handle_key(KeyEvent::new(key, KeyModifiers::NONE));
                render_at(&mut state, width, 30);
                assert_eq!(state.regions.conversation, state.body_area);
                assert_eq!(state.input.text, "keep draft");
            }
        }
    }

    #[test]
    fn recovery_actions_remain_public_without_a_diagnostic_panel() {
        let mut metadata = metadata();
        metadata.recovery_events =
            vec![clew::ThreadRecoveryEvent::TailBytesDiscarded { bytes: 17 }];
        let mut state = TuiState::new(metadata);
        let feedback = state.public_feedback();
        assert!(feedback.contains("17"));
        assert_eq!(state.conversation.messages.len(), 1);
        render_at(&mut state, 60, 30);
        render_at(&mut state, 160, 30);
        assert_eq!(state.conversation.messages.len(), 1);
    }

    #[test]
    fn scoped_feedback_long_input_error_has_a_visible_and_scrollable_full_text_route() {
        let mut state = state();
        let error = format!("{} FULL-ERROR-END", "long recovery detail ".repeat(150));
        state.report_input_feedback(super::ComposerFeedback::Submission(error.clone().into()));
        state.input = "draft remains editable".to_owned().into();
        let rendered = rendered_activity(&mut state, 60);
        assert!(!rendered.contains("F3 查看完整提示"));
        assert!(state.public_feedback().contains(&error));
        state.handle_key(KeyEvent::new(KeyCode::Home, KeyModifiers::CONTROL));
        render_at(&mut state, 60, 30);
        state.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        assert!(state.conversation_scroll.offset > 0);
        assert_eq!(state.input.text, "draft remains editable");
    }

    #[test]
    fn composer_status_keeps_project_and_model_muted_after_failure() {
        let mut state = state();
        state.activity.phase = super::RunPhase::Failed;
        state.model_presentation = Some(crate::app_config::ModelPresentation {
            name: "current-model".into(),
            reasoning: clew::ReasoningPolicy::Off,
        });
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let row = state.input_region.y - 1;
        let buffer = terminal.backend().buffer();
        let text: String = (0..50).map(|x| buffer[(x, row)].symbol()).collect();
        assert!(text.contains(super::window_title::project_name(&state.repository_root)));
        assert!(
            (0..100)
                .filter(|&x| buffer[(x, row)].symbol() != " ")
                .all(|x| buffer[(x, row)].fg == super::theme::MUTED)
        );
        state.report_input_feedback(super::ComposerFeedback::UnknownCommand("/bad".into()));
    }

    #[test]
    fn scoped_feedback_configuration_details_do_not_turn_into_input_restrictions() {
        let mut state = state();
        assert!(state.public_feedback().is_empty());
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
            detail: Default::default(),
            search_text: String::new(),
            available: true,
            current: false,
        }]);
        let mut preferences = super::TuiPreferences {
            switched_session_popup: old.sessions.take(),
            ..Default::default()
        };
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

#[cfg(test)]
pub(crate) fn application_port_projection_fixture(
    view: clew::RestoredSessionView,
    observations: Vec<RunObservation>,
    answer: clew::FinalAnswer,
) -> Vec<String> {
    let mut state = TuiState::new(TuiMetadata {
        access_context: Default::default(),
        thread_id: "fixture-thread".into(),
        session_id: "fixture-session".into(),
        repository_root: "fixture".into(),
        model_presentation: None,
        model_profiles: Vec::new(),
        user_images_supported: None,
        restored_session: Some(view),
        recovery_events: Vec::new(),
        instruction_notice: None,
        initial_question: None,
    });
    state.delivery.steering_enabled = true;
    state.begin_input_turn(&clew::TurnInput::new("second-input", "second question").unwrap());
    for observation in observations {
        state.observe(observation);
    }
    state.finish_turn(Ok(answer));
    state
        .conversation
        .iter()
        .map(|entry| entry.to_string())
        .collect()
}
