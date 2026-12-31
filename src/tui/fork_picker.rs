//! Select a committed turn boundary. Persistence stays in ConversationCatalog.
use super::{
    ManagedTuiContext, MessagePresentation, TuiState, UiAction, modal, theme, wrap_conversation,
};
use clew::i18n::{LocaleSnapshot, Text, messages};
use clew::{
    ConversationCatalog, ConversationFork, ConversationForkError, ForkPoint, ForkPoints,
    JsonlThreadStore, ThreadReadHandle,
};
use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use futures::FutureExt;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    widgets::{List, ListItem, ListState, Paragraph},
};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Request {
    Latest,
    History,
    At(u64),
}

pub(super) struct ForkPopup {
    points: Vec<ForkPoint>,
    selected: usize,
    offset: usize,
    area: Rect,
    truncated: bool,
    feedback: Option<Text>,
    completed: bool,
    pending: bool,
    feedback_scroll: u16,
    feedback_max_scroll: u16,
}

impl ForkPopup {
    fn new(points: ForkPoints) -> Self {
        Self {
            points: points.points,
            selected: 0,
            offset: 0,
            area: Rect::default(),
            truncated: points.truncated,
            feedback: None,
            completed: false,
            pending: false,
            feedback_scroll: 0,
            feedback_max_scroll: 0,
        }
    }

    pub(super) fn handle_key(&mut self, key: KeyCode) -> Option<UiAction> {
        if key == KeyCode::Esc || self.completed && key == KeyCode::Enter {
            return None;
        }
        if self.pending {
            return Some(UiAction::Continue);
        }
        if self.completed || self.feedback.is_some() {
            match key {
                KeyCode::PageUp => self.feedback_scroll = self.feedback_scroll.saturating_sub(1),
                KeyCode::PageDown => {
                    self.feedback_scroll = self
                        .feedback_scroll
                        .saturating_add(1)
                        .min(self.feedback_max_scroll)
                }
                _ => {}
            }
            if self.completed || matches!(key, KeyCode::PageUp | KeyCode::PageDown) {
                return Some(UiAction::Continue);
            }
        }
        let page = usize::from(self.area.height).max(1);
        match key {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = self.selected.saturating_add(1),
            KeyCode::PageUp => self.selected = self.selected.saturating_sub(page),
            KeyCode::PageDown => self.selected = self.selected.saturating_add(page),
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = self.points.len().saturating_sub(1),
            KeyCode::Enter => {
                return Some(
                    self.points
                        .get(self.selected)
                        .map_or(UiAction::Continue, |point| {
                            UiAction::Fork(Request::At(point.sequence))
                        }),
                );
            }
            _ => return Some(UiAction::Continue),
        }
        self.selected = self.selected.min(self.points.len().saturating_sub(1));
        self.feedback = None;
        self.feedback_scroll = 0;
        Some(UiAction::Continue)
    }

    pub(super) fn handle_mouse(&mut self, event: MouseEvent) {
        if self.completed {
            return;
        }
        match event.kind {
            MouseEventKind::ScrollUp => {
                self.handle_key(KeyCode::Up);
            }
            MouseEventKind::ScrollDown => {
                self.handle_key(KeyCode::Down);
            }
            MouseEventKind::Down(MouseButton::Left)
                if self.area.contains((event.column, event.row).into()) =>
            {
                let index = self.offset + usize::from(event.row - self.area.y);
                if index < self.points.len() {
                    self.selected = index;
                    self.feedback = None;
                }
            }
            _ => {}
        }
    }

    pub(super) fn draw(&mut self, frame: &mut Frame<'_>, locale: &LocaleSnapshot) {
        self.area = Rect::default();
        modal::dim(frame);
        let area = modal::area(frame.area(), 100, 24);
        let body = modal::panel(frame, area, &locale.format(&messages::fork_title()));
        if body.height == 0 || body.width == 0 {
            return;
        }
        let scope = wrap_conversation(&locale.format(&messages::fork_scope_notice()), body.width);
        let help = wrap_conversation(
            &locale.format(&if self.completed {
                messages::fork_result_help()
            } else {
                messages::fork_help()
            }),
            body.width,
        );
        let feedback = self
            .feedback
            .as_ref()
            .map(|value| locale.text(value))
            .or_else(|| {
                self.truncated
                    .then(|| locale.format(&messages::fork_truncated()))
            });
        let feedback_lines = feedback
            .map(|text| wrap_conversation(&text, body.width))
            .unwrap_or_default();
        if self.completed {
            let help_height = (help.len() as u16).min(body.height.saturating_sub(1));
            let feedback_height = body.height.saturating_sub(help_height);
            self.feedback_max_scroll = feedback_lines
                .len()
                .saturating_sub(usize::from(feedback_height))
                as u16;
            self.feedback_scroll = self.feedback_scroll.min(self.feedback_max_scroll);
            frame.render_widget(
                Paragraph::new(feedback_lines.join("\n"))
                    .scroll((self.feedback_scroll, 0))
                    .style(Style::default().fg(theme::SUCCESS)),
                Rect::new(body.x, body.y, body.width, feedback_height),
            );
            frame.render_widget(
                Paragraph::new(help.join("\n")).style(Style::default().fg(theme::MUTED)),
                Rect::new(body.x, body.bottom() - help_height, body.width, help_height),
            );
            return;
        }
        // In small terminals the actionable list wins over repeated explanatory copy.
        let top = if body.height >= 10 {
            (scope.len() as u16).min(3)
        } else {
            0
        };
        let help_height = (help.len() as u16).min(body.height.saturating_sub(top + 1));
        let feedback_height =
            (feedback_lines.len() as u16).min(body.height.saturating_sub(top + help_height + 1));
        let bottom = feedback_height + help_height;
        frame.render_widget(
            Paragraph::new(scope.join("\n")).style(Style::default().fg(theme::MUTED)),
            Rect::new(body.x, body.y, body.width, top),
        );
        self.area = Rect::new(
            body.x,
            body.y + top,
            body.width,
            body.height.saturating_sub(top + bottom),
        );
        if self.area.height > 0 {
            let items = self
                .points
                .iter()
                .map(|point| {
                    // Historical text remains inert data, including terminal controls.
                    let label: String = point
                        .label
                        .chars()
                        .map(|ch| if ch.is_control() { ' ' } else { ch })
                        .collect();
                    ListItem::new(format!("#{}  {label}", point.ordinal))
                })
                .collect::<Vec<_>>();
            let mut state = ListState::default()
                .with_selected(Some(self.selected))
                .with_offset(self.offset);
            frame.render_stateful_widget(
                List::new(items)
                    .highlight_symbol("› ")
                    .highlight_style(Style::default().fg(theme::ACCENT).bg(theme::SELECTED)),
                self.area,
                &mut state,
            );
            self.offset = state.offset();
        }
        self.feedback_max_scroll = feedback_lines
            .len()
            .saturating_sub(usize::from(feedback_height)) as u16;
        self.feedback_scroll = self.feedback_scroll.min(self.feedback_max_scroll);
        frame.render_widget(
            Paragraph::new(feedback_lines.join("\n"))
                .scroll((self.feedback_scroll, 0))
                .style(Style::default().fg(theme::WARNING)),
            Rect::new(
                body.x,
                body.bottom().saturating_sub(bottom),
                body.width,
                feedback_height,
            ),
        );
        frame.render_widget(
            Paragraph::new(help.join("\n")).style(Style::default().fg(theme::MUTED)),
            Rect::new(
                body.x,
                body.bottom().saturating_sub(help_height),
                body.width,
                help_height,
            ),
        );
    }
}

fn fail(state: &mut TuiState, text: Text) {
    if let Some(popup) = &mut state.fork_picker {
        popup.feedback = Some(text);
        popup.pending = false;
        popup.feedback_scroll = 0;
    } else {
        state.notify_local(super::LocalNotice::UrgentError(text));
    }
}

enum WorkResult {
    Points(Result<ForkPoints, ConversationForkError>),
    Created(Result<ConversationFork, ConversationForkError>),
}

pub(super) struct Work {
    generation: u64,
    task: tokio::task::JoinHandle<WorkResult>,
}

fn create(
    catalog: &ConversationCatalog,
    source: &str,
    target: &str,
    cutoff: Option<u64>,
    live: Option<&ThreadReadHandle>,
) -> Result<ConversationFork, ConversationForkError> {
    let mut result = catalog.fork_conversation(source, target, cutoff, live);
    if result == Err(ConversationForkError::Storage)
        && let Ok(Some(receipt)) = catalog.fork_receipt(source, target, cutoff)
    {
        result = Ok(receipt);
    }
    result
}

fn show_points(state: &mut TuiState, points: Result<ForkPoints, ConversationForkError>) {
    match points {
        Ok(points) if points.points.is_empty() => {
            fail(state, messages::fork_no_completed_turn().into())
        }
        Ok(points) => {
            state.reset_selection_for_view();
            state.fork_picker = Some(ForkPopup::new(points));
        }
        Err(error) => fail(state, messages::fork_failed(error.code()).into()),
    }
}

fn show_created(
    state: &mut TuiState,
    result: Result<ConversationFork, ConversationForkError>,
    background: bool,
) -> Option<String> {
    match result {
        Ok(result) => {
            state.fork_attempt = None;
            if !background {
                state.fork_picker = None;
                return Some(result.thread_id);
            }
            let notice: Text = if state.running {
                messages::fork_created_background(result.thread_id)
            } else {
                messages::fork_created_saved(result.thread_id)
            }
            .into();
            if let Some(popup) = &mut state.fork_picker {
                popup.feedback = Some(notice.clone());
                popup.completed = true;
                popup.pending = false;
                popup.feedback_scroll = 0;
            }
            state.notify_local(super::LocalNotice::Notice(notice));
        }
        Err(error) => {
            let message = if error == ConversationForkError::NoCompletedTurn {
                messages::fork_no_completed_turn()
            } else {
                messages::fork_failed(error.code())
            };
            fail(state, message.into());
        }
    }
    None
}

/// Poll from the same UI loop. A result started while running never switches the
/// conversation, even if its source turn finished before this projection.
pub(super) fn service(state: &mut TuiState) -> bool {
    let Some(work) = &mut state.fork_work else {
        return false;
    };
    let Some(result) = (&mut work.task).now_or_never() else {
        return false;
    };
    let generation = work.generation;
    state.fork_work = None;
    let current_view = state.fork_generation == generation;
    if current_view && let Some(popup) = &mut state.fork_picker {
        popup.pending = false;
    }
    match result {
        Ok(WorkResult::Points(points)) if current_view => show_points(state, points),
        Ok(WorkResult::Points(_)) => {} // An explicitly closed selector is not reopened.
        Ok(WorkResult::Created(result)) => {
            show_created(state, result, true);
        }
        Err(_) => fail(
            state,
            messages::fork_failed("fork_storage_unavailable").into(),
        ),
    }
    true
}

/// Idle work is synchronous; only active turns use the existing Tokio blocking
/// pool so file scanning/copying never stalls their driver or approval input.
pub(super) fn execute(
    state: &mut TuiState,
    managed: Option<&ManagedTuiContext>,
    live: Option<&ThreadReadHandle>,
    request: Request,
) -> Option<PathBuf> {
    let Some(managed) = managed.filter(|context| context.current_path.is_some()) else {
        fail(state, messages::fork_no_source().into());
        return None;
    };
    if state.fork_work.is_some() {
        return None;
    }
    let query = request == Request::History || request == Request::Latest && state.running;
    let cutoff = match request {
        Request::At(sequence) => Some(sequence),
        _ => None,
    };
    let target = if query {
        None
    } else {
        let id = state
            .fork_attempt
            .as_ref()
            .filter(|(previous, _)| *previous == cutoff)
            .map(|(_, target)| target.clone())
            .unwrap_or_else(|| crate::new_runtime_id("fork"));
        state.fork_attempt = Some((cutoff, id.clone()));
        Some(id)
    };
    if state.running {
        let catalog = managed.catalog.clone();
        let source = state.thread_id.clone();
        let live = live.cloned();
        if state.fork_picker.is_none() {
            state.reset_selection_for_view();
            state.fork_picker = Some(ForkPopup::new(ForkPoints {
                points: Vec::new(),
                active: true,
                truncated: false,
            }));
        }
        let popup = state.fork_picker.as_mut().unwrap();
        popup.pending = true;
        popup.feedback = Some(messages::fork_working().into());
        state.fork_generation = state.fork_generation.wrapping_add(1);
        state.fork_work = Some(Work {
            generation: state.fork_generation,
            task: tokio::task::spawn_blocking(move || match target {
                Some(target) => {
                    WorkResult::Created(create(&catalog, &source, &target, cutoff, live.as_ref()))
                }
                None => WorkResult::Points(catalog.fork_points(&source, live.as_ref())),
            }),
        });
        return None;
    }
    if query {
        show_points(state, managed.catalog.fork_points(&state.thread_id, live));
        return None;
    }
    let result = create(
        &managed.catalog,
        &state.thread_id,
        target.as_deref().unwrap(),
        cutoff,
        live,
    );
    show_created(state, result, false)
        .map(|id| managed.catalog.workspace_dir().join(format!("{id}.jsonl")))
}

pub(super) fn show_origin(state: &mut TuiState, managed: Option<&ManagedTuiContext>) {
    if state.fork_origin_shown {
        return;
    }
    state.fork_origin_shown = true;
    if let Some(path) = managed.and_then(|context| context.current_path.as_ref())
        && let Ok(Some((source, cutoff))) = JsonlThreadStore::fork_origin(path)
    {
        state.conversation.push_product(
            MessagePresentation::LocalNotice,
            messages::fork_origin(cutoff, source),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SessionPort, TurnRequest, draw};
    use super::*;
    use clew::{
        Agent, AgentLimits, ConversationCatalog, HistoryEntry, Model, ModelError, ModelRequest,
        ModelResponse, RepositoryBinding, SessionIdentity,
    };
    use crossterm::event::{Event, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::sync::{Notify, Semaphore};

    #[derive(Clone)]
    struct Replies {
        count: Arc<AtomicUsize>,
        entered: Arc<Notify>,
        release: Arc<Semaphore>,
    }
    impl Model for Replies {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            let count = self.count.fetch_add(1, Ordering::SeqCst) + 1;
            if count == 3 {
                self.entered.notify_one();
                self.release.acquire().await.unwrap().forget();
            }
            Ok(ModelResponse::final_text(format!("answer {count}")))
        }
    }

    fn fixture() -> (
        tempfile::TempDir,
        ManagedTuiContext,
        Agent<Replies>,
        TuiState,
        Replies,
    ) {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("project")).unwrap();
        let repository = RepositoryBinding::new(root.path().join("project")).unwrap();
        let catalog = ConversationCatalog::at(root.path().join("data"), repository).unwrap();
        let store = catalog.create("source").unwrap();
        let context = ManagedTuiContext {
            policy_store: None,
            current_path: Some(store.path().to_owned()),
            catalog,
            model_management: None,
            collaboration: None,
        };
        let model = Replies {
            count: Arc::new(AtomicUsize::new(0)),
            entered: Arc::new(Notify::new()),
            release: Arc::new(Semaphore::new(0)),
        };
        let agent = Agent::new(
            model.clone(),
            AgentLimits::new(4, 1_000_000).unwrap(),
            SessionIdentity::new("source", "source-session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        let mut metadata = super::super::tests::metadata();
        metadata.thread_id = "source".into();
        let mut state = TuiState::new(metadata);
        state.managed_commands = true;
        (root, context, agent, state, model)
    }

    async fn finish_work(state: &mut TuiState) {
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while state.fork_work.is_some() {
                service(state);
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn active_query_waiting_escape_closes_before_result_without_reopening() {
        let (_root, context, mut agent, mut state, _) = fixture();
        agent.run_turn("first prompt").await.unwrap();
        state.running = true;
        execute(
            &mut state,
            Some(&context),
            agent.thread_read_handle().as_ref(),
            Request::History,
        );
        assert!(state.fork_picker.as_ref().unwrap().pending);
        assert!(!state.escape_cancels_turn());
        state.handle_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(state.fork_picker.is_none());
        finish_work(&mut state).await;
        assert!(state.fork_picker.is_none());
        assert!(state.running);
        assert_eq!(context.catalog.list().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn idle_latest_fork_returns_real_new_root_and_source_remains_unchanged() {
        let (_root, context, mut agent, mut state, _) = fixture();
        agent.run_turn("first prompt").await.unwrap();
        agent.run_turn("second prompt").await.unwrap();
        let path = context.current_path.as_ref().unwrap();
        let before = std::fs::read(path).unwrap();
        let target = execute(
            &mut state,
            Some(&context),
            agent.thread_read_handle().as_ref(),
            Request::Latest,
        )
        .unwrap();
        assert_ne!(&target, path);
        assert_eq!(before, std::fs::read(path).unwrap());
        let fork = JsonlThreadStore::open(&target).unwrap();
        assert!(fork.restored_history().entries().iter().any(
            |entry| matches!(entry, HistoryEntry::UserMessage(text) if text == "second prompt")
        ));
        assert!(state.fork_picker.is_none());
        let mut new_context = context;
        new_context.current_path = Some(target);
        show_origin(&mut state, Some(&new_context));
        show_origin(&mut state, Some(&new_context));
        let feedback = state.public_feedback();
        assert_eq!(feedback.matches("source").count(), 1, "{feedback}");
    }

    #[tokio::test]
    async fn active_fork_chooses_exact_completed_turn_without_cancel_or_auto_navigation() {
        let (_root, context, mut agent, mut state, probes) = fixture();
        agent.run_turn("first prompt").await.unwrap();
        agent.run_turn("second prompt").await.unwrap();
        let count = probes.count.clone();
        let entered = probes.entered.clone();
        let release = probes.release.clone();
        let mut session = SessionPort::new(agent);
        let live = session.thread_read_handle();
        let (turn, _, _, cancellation) =
            session.start(TurnRequest::Question("third pending prompt".into()));
        tokio::pin!(turn);
        tokio::select! {
            _ = &mut turn => panic!("third request should wait"),
            _ = entered.notified() => {}
        }
        state.running = true;
        state.delivery.steering_enabled = true;
        let source_before = std::fs::read(context.current_path.as_ref().unwrap()).unwrap();
        assert!(execute(&mut state, Some(&context), live.as_ref(), Request::Latest).is_none());
        assert_eq!(
            context.catalog.list().unwrap().len(),
            1,
            "opening the selector must not fork"
        );
        assert!(!state.escape_cancels_turn());
        assert!(!state.composer_accepts_paste());
        finish_work(&mut state).await;
        let popup = state.fork_picker.as_mut().unwrap();
        assert_eq!(popup.points.len(), 2);
        popup.handle_key(KeyCode::Down);
        let Some(UiAction::Fork(request)) = popup.handle_key(KeyCode::Enter) else {
            panic!("exact point required")
        };
        assert!(execute(&mut state, Some(&context), live.as_ref(), request).is_none());
        assert!(state.running);
        assert!(!cancellation.is_cancelled());
        assert_eq!(
            count.load(Ordering::SeqCst),
            3,
            "fork must not sample a model"
        );
        assert_eq!(
            source_before,
            std::fs::read(context.current_path.as_ref().unwrap()).unwrap()
        );
        // Keep the UI result unapplied while the genuine source driver finishes.
        assert!(state.fork_work.is_some());
        release.add_permits(1);
        assert!(matches!(
            turn.await,
            super::super::TurnCompletion::Regular(Ok(_))
        ));
        state.running = false;
        finish_work(&mut state).await;
        let popup = state.fork_picker.as_mut().unwrap();
        assert!(popup.completed);
        assert!(
            !state
                .locale
                .text(popup.feedback.as_ref().unwrap())
                .contains("仍在运行")
        );
        assert!(
            popup.handle_key(KeyCode::Enter).is_none(),
            "success Enter closes, never forks twice"
        );
        assert_eq!(context.catalog.list().unwrap().len(), 2);
        let target = context
            .catalog
            .list()
            .unwrap()
            .into_iter()
            .find(|entry| entry.thread_id() != Some("source"))
            .unwrap();
        let fork = JsonlThreadStore::open(target.path()).unwrap();
        let history = format!("{:?}", fork.restored_history().entries());
        assert!(history.contains("first prompt") && history.contains("answer 1"));
        assert!(!history.contains("second prompt") && !history.contains("third pending"));
        state.handle_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(state.fork_picker.is_none());
        assert!(!cancellation.is_cancelled());
    }

    #[tokio::test]
    async fn retry_reuses_one_operation_identity_and_reads_existing_fork() {
        let (_root, context, mut agent, mut state, _) = fixture();
        agent.run_turn("first prompt").await.unwrap();
        let live = agent.thread_read_handle();
        context
            .catalog
            .fork_conversation("source", "fork-lost-receipt", None, live.as_ref())
            .unwrap();
        // Simulate only the UI losing its receipt; the canonical operation already exists.
        state.fork_attempt = Some((None, "fork-lost-receipt".into()));
        agent.run_turn("later prompt").await.unwrap();
        let path = execute(&mut state, Some(&context), live.as_ref(), Request::Latest).unwrap();
        assert!(path.ends_with("fork-lost-receipt.jsonl"));
        assert_eq!(context.catalog.list().unwrap().len(), 2);
        let fork = JsonlThreadStore::open(path).unwrap();
        let history = format!("{:?}", fork.restored_history().entries());
        assert!(history.contains("first prompt"));
        assert!(!history.contains("later prompt"));
        assert!(state.fork_attempt.is_none());
    }

    #[test]
    fn missing_source_and_no_completed_turn_do_not_create_or_navigate() {
        let (_root, context, agent, mut state, _) = fixture();
        assert!(execute(&mut state, None, None, Request::Latest).is_none());
        assert!(state.public_feedback().contains("受管"));
        assert!(
            execute(
                &mut state,
                Some(&context),
                agent.thread_read_handle().as_ref(),
                Request::History
            )
            .is_none()
        );
        assert!(state.public_feedback().contains("已完成"));
        assert_eq!(context.catalog.list().unwrap().len(), 1);
    }

    #[test]
    fn chooser_keeps_scroll_selection_and_safe_keys_in_small_and_wide_terminals() {
        for (width, height) in [(35, 12), (100, 28)] {
            let mut state = TuiState::new(super::super::tests::metadata());
            state.running = true;
            state.delivery.steering_enabled = true;
            state.input = "keep unsent".to_owned().into();
            state.fork_picker = Some(ForkPopup::new(ForkPoints {
                points: (1..=32)
                    .rev()
                    .map(|sequence| ForkPoint {
                        sequence,
                        ordinal: sequence,
                        label: format!("第{sequence}轮 completed question"),
                    })
                    .collect(),
                active: true,
                truncated: true,
            }));
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            state.handle_event(Event::Paste("must not paste".into()));
            state.handle_event(Event::Key(KeyEvent::new(
                KeyCode::Char('g'),
                KeyModifiers::CONTROL,
            )));
            assert!(!state.collaboration.is_open());
            assert_eq!(state.input.text, "keep unsent");
            state.handle_event(Event::Key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE)));
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let popup = state.fork_picker.as_ref().unwrap();
            assert_eq!(popup.selected, 31);
            assert!(popup.offset > 0);
            let buffer = terminal.backend().buffer();
            let mut visible = String::new();
            for y in 0..height {
                let mut x = 0;
                while x < width {
                    let symbol = buffer[(x, y)].symbol();
                    visible.push_str(symbol);
                    x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                }
                visible.push('\n');
            }
            assert!(visible.contains("已完成"), "{visible}");
            assert!(visible.contains("第1轮"), "{visible}");
            assert!(matches!(
                state.handle_event(Event::Key(KeyEvent::new(
                    KeyCode::Enter,
                    KeyModifiers::NONE
                ))),
                UiAction::Fork(Request::At(1))
            ));
            state.handle_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
            assert!(state.fork_picker.is_none());
            assert_eq!(state.input.text, "keep unsent");
        }
    }
}
