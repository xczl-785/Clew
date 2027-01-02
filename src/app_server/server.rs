use super::wire::{self, Command, Frame, HumanDecision, Request, SkillReference};
use crate::application_host::{ApprovalPort, EscapePort, SessionPort, TurnCompletion, TurnRequest};
use clew::approvals::{ApprovalMode, ApprovalRequest, Decision};
use clew::desktop_display::{DesktopDisplay, DesktopReply, DesktopRequest, DisplayOutcome};
use clew::skills::{SkillRefreshOutcome, SkillSelection, SkillsSession, skill_mentions};
use clew::{
    Compactor, ContextTokenSource, FinalAnswer, Model, ModelErrorKind, ModelErrorReason,
    ModelFailureFacts, RunObservation, ToolExecutionRuntime, ToolExecutor, TraceEvent,
    TurnCancellation, TurnError, TurnInput,
};
use futures::{FutureExt, StreamExt};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

const CONTROL_WINDOW: usize = 12;
const READER_OPEN: u8 = 0;
const READER_EOF: u8 = 1;
const READER_BAD_FRAME: u8 = 2;
const WRITE_DEADLINE: Duration = Duration::from_secs(4);

enum ForkRequest {
    Points,
    ReadLatestReceipt {
        target_id: String,
    },
    Create {
        target_id: String,
        cutoff: Option<u64>,
    },
}

pub(super) struct Outbound {
    pub(super) frame: Frame,
    pub(super) written: Option<oneshot::Sender<()>>,
}

/// Only these threads touch child-pipe blocking IO. They cannot own a session
/// or approval. A stalled OS write cannot prevent the application from closing.
struct PeerWire {
    control: crate::peer_threads::PeerThreadControl,
    signals: mpsc::Receiver<Value>,
    offer_requested: bool,
    desktop_bound: bool,
    last_offer: Option<String>,
}
pub struct Transport {
    incoming: mpsc::Receiver<io::Result<Request>>,
    control: mpsc::Sender<Outbound>,
    events: mpsc::Sender<Outbound>,
    approvals: mpsc::Sender<Outbound>,
    writer_closed: oneshot::Receiver<()>,
    reader_state: Arc<AtomicU8>,
    write_started: Arc<Mutex<Option<std::time::Instant>>>,
    repo: Option<String>,
    thread: Option<String>,
    fork_catalog: Option<clew::ConversationCatalog>,
    fork_pending: Arc<std::sync::atomic::AtomicBool>,
    files: crate::desktop_extensions::FileSuggestions,
    last_id: u64,
    initialized: bool,
    next_event: u64,
    display: Option<(DesktopDisplay, mpsc::Receiver<DesktopRequest>)>,
    peer: Option<PeerWire>,
}

impl Transport {
    pub fn stdio() -> io::Result<Self> {
        Self::attach(io::BufReader::new(io::stdin()), io::stdout())
    }

    pub(super) fn attach(
        input: impl io::BufRead + Send + 'static,
        output: impl io::Write + Send + 'static,
    ) -> io::Result<Self> {
        Self::attach_with_event_window(input, output, wire::EVENT_WINDOW)
    }

    pub(super) fn attach_with_event_window(
        mut input: impl io::BufRead + Send + 'static,
        mut output: impl io::Write + Send + 'static,
        event_window: usize,
    ) -> io::Result<Self> {
        let (commands, incoming) = mpsc::channel(wire::REQUEST_WINDOW);
        let (control, mut responses) = mpsc::channel::<Outbound>(CONTROL_WINDOW);
        let (approvals, mut prompts) = mpsc::channel::<Outbound>(wire::APPROVAL_WINDOW);
        let (events, mut facts) = mpsc::channel::<Outbound>(event_window);
        let (closed_tx, writer_closed) = oneshot::channel();
        let reader_state = Arc::new(AtomicU8::new(READER_OPEN));
        let reader_health = reader_state.clone();
        std::thread::Builder::new()
            .name("cba-stdio-requests".into())
            .spawn(move || {
                loop {
                    match wire::read_blocking(&mut input) {
                        Ok(Some(request)) => {
                            if commands.blocking_send(Ok(request)).is_err() {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(error) => {
                            reader_health.store(READER_BAD_FRAME, Ordering::Release);
                            let _ = commands.blocking_send(Err(error));
                            break;
                        }
                    }
                }
                let _ = reader_health.compare_exchange(
                    READER_OPEN,
                    READER_EOF,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            })?;
        let rt = tokio::runtime::Handle::current();
        let write_started = Arc::new(Mutex::new(None));
        let write_health = write_started.clone();
        std::thread::Builder::new()
            .name("cba-stdio-output".into())
            .spawn(move || {
                loop {
                    let message = rt.block_on(async {
                        tokio::select! {
                            Some(response) = responses.recv() => Some(response),
                            Some(prompt) = prompts.recv() => Some(prompt),
                            Some(event) = facts.recv() => Some(event),
                            else => None,
                        }
                    });
                    let Some(message) = message else {
                        break;
                    };
                    *write_health.lock().unwrap() = Some(std::time::Instant::now());
                    let result = wire::write_blocking(&mut output, &message.frame);
                    *write_health.lock().unwrap() = None;
                    if let Err(error) = result {
                        if matches!(message.frame, Frame::Event { seq: 0, .. })
                            && error.kind() == io::ErrorKind::InvalidData
                        {
                            continue; // oversized preview never puts a partial frame on the pipe
                        }
                        break;
                    }
                    if let Some(written) = message.written {
                        let _ = written.send(());
                    }
                }
                let _ = closed_tx.send(());
            })?;
        Ok(Self {
            incoming,
            control,
            events,
            approvals,
            writer_closed,
            reader_state,
            write_started,
            repo: None,
            thread: None,
            fork_catalog: None,
            fork_pending: Arc::default(),
            files: Default::default(),
            last_id: 0,
            initialized: false,
            next_event: 0,
            display: None,
            peer: None,
        })
    }

    pub(super) fn bind_identity(mut self, repo: String, thread: Option<String>) -> Self {
        self.repo = Some(repo);
        self.thread = thread;
        self
    }

    pub(super) fn bind_fork_catalog(mut self, catalog: clew::ConversationCatalog) -> Self {
        self.fork_catalog = Some(catalog);
        self
    }

    // The source writer remains attached and keeps driving its own turn. Neither
    // reading the prefix nor building the independent target holds the event pump.
    fn start_fork(
        &self,
        id: u64,
        live: Option<clew::ThreadReadHandle>,
        work: ForkRequest,
    ) -> io::Result<()> {
        let (Some(catalog), Some(live)) = (self.fork_catalog.clone(), live) else {
            return self.response(id, Err("fork_invalid_source"));
        };
        let thread = live.thread_id().to_owned();
        if self.fork_pending.swap(true, Ordering::AcqRel) {
            return self.response(id, Err("fork_request_in_progress"));
        }
        let pending = self.fork_pending.clone();
        let control = self.control.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                match work {
                    ForkRequest::Points => catalog
                        .fork_points(&thread, Some(&live))
                        .map(|points| json!(points)),
                    ForkRequest::ReadLatestReceipt { target_id } => catalog
                        .fork_receipt(&thread, &target_id, None)
                        .and_then(|receipt| receipt.ok_or(clew::ConversationForkError::Busy))
                        .map(|result| json!(result)),
                    ForkRequest::Create { target_id, cutoff } => catalog
                        .fork_conversation(&thread, &target_id, cutoff, Some(&live))
                        .map(|result| json!(result)),
                }
                .map_err(|error| error.code().to_owned())
            })
            .await
            .unwrap_or_else(|_| Err("fork_storage_unavailable".into()));
            pending.store(false, Ordering::Release);
            let _ = control
                .send(Outbound {
                    frame: Frame::Response { id, result },
                    written: None,
                })
                .await;
        });
        Ok(())
    }

    pub(super) fn bind_files(
        mut self,
        source: Option<(
            clew::file_search::FileSearchSource,
            clew::ToolExecutionRuntime,
        )>,
    ) -> Self {
        self.files = crate::desktop_extensions::FileSuggestions::new(source);
        self
    }

    pub(super) fn bind_peer_threads(
        mut self,
        peer: Option<(
            crate::peer_threads::PeerThreadControl,
            mpsc::Receiver<Value>,
        )>,
    ) -> Self {
        self.peer = peer.map(|(control, signals)| PeerWire {
            control,
            signals,
            offer_requested: false,
            desktop_bound: false,
            last_offer: None,
        });
        self
    }

    fn peer_control(&self) -> Result<crate::peer_threads::PeerThreadControl, &'static str> {
        self.peer
            .as_ref()
            .map(|peer| peer.control.clone())
            .ok_or("peer_threads_disabled")
    }

    fn disable_peer_threads(&mut self, revision: u64) -> Result<Value, &'static str> {
        let peer = self.peer.as_mut().ok_or("peer_threads_disabled")?;
        let result = peer.control.disable(revision);
        if !peer.control.enabled() {
            peer.offer_requested = false;
            peer.last_offer = None;
            while peer.signals.try_recv().is_ok() {}
        }
        result.map(|()| json!({"enabled":false}))
    }

    fn publish_peer_signals(&mut self) -> io::Result<()> {
        let writer = self.events.clone();
        for _ in 0..4 {
            let Ok(slot) = writer.try_reserve() else {
                break;
            };
            let Some(peer) = self.peer.as_mut() else {
                break;
            };
            if !peer.control.enabled() {
                break;
            }
            let Ok(signal) = peer.signals.try_recv() else {
                break;
            };
            self.commit_fact(slot, signal)?;
        }
        Ok(())
    }

    fn stage_peer_offer(&mut self, target: &str, dispatch_id: &str) -> Result<Value, &'static str> {
        let peer = self.peer.as_mut().ok_or("peer_threads_disabled")?;
        peer.control.offer(target, Some(dispatch_id))?;
        peer.offer_requested = true;
        Ok(json!({"accepted":true}))
    }

    async fn offer_peer_when_idle(&mut self, thread: &str) -> io::Result<()> {
        let Some(peer) = self.peer.as_mut() else {
            return Ok(());
        };
        if !peer.offer_requested || !peer.control.enabled() {
            return Ok(());
        }
        peer.offer_requested = false;
        let next = peer.control.offer(thread, None).ok().flatten();
        if next == peer.last_offer {
            return Ok(());
        }
        peer.last_offer = next.clone();
        self.enqueue_required(json!({"type":"peer_thread_offer","dispatch_id":next}))
            .await
    }

    pub(super) fn bind_desktop_display(
        mut self,
        capability: DesktopDisplay,
        requests: mpsc::Receiver<DesktopRequest>,
    ) -> Self {
        self.display = Some((capability, requests));
        self
    }

    fn validate(&mut self, request: &Request) -> io::Result<()> {
        if request.id <= self.last_id {
            return Err(wire::invalid("out_of_order_request_id"));
        }
        self.last_id = request.id;
        Ok(())
    }
    fn response(&self, id: u64, result: Result<Value, &str>) -> io::Result<()> {
        if self.reader_state.load(Ordering::Acquire) != READER_OPEN {
            return Err(wire::invalid("peer_disconnected"));
        }
        self.control
            .try_send(Outbound {
                frame: Frame::Response {
                    id,
                    result: result.map_err(str::to_owned),
                },
                written: None,
            })
            .map_err(|_| wire::invalid("response_transport_unavailable"))
    }

    async fn close(&self, id: u64) -> io::Result<()> {
        with_write_deadline(self.close_fence(id)).await
    }

    async fn close_fence(&self, id: u64) -> io::Result<()> {
        let (tx, rx) = oneshot::channel();
        // A successful close is a physical-write fence after previously
        // enqueued facts. The control lane could overtake those facts.
        self.events
            .send(Outbound {
                frame: Frame::Response {
                    id,
                    result: Ok(json!({"closed":true})),
                },
                written: Some(tx),
            })
            .await
            .map_err(|_| wire::invalid("writer_closed"))?;
        rx.await.map_err(|_| wire::invalid("writer_closed"))
    }

    async fn enqueue_required(&mut self, body: Value) -> io::Result<()> {
        let writer = self.events.clone();
        let slot = writer
            .reserve()
            .await
            .map_err(|_| wire::invalid("writer_closed"))?;
        self.commit_fact(slot, body)
    }

    fn commit_fact(&mut self, slot: mpsc::Permit<'_, Outbound>, body: Value) -> io::Result<()> {
        let seq = self
            .next_event
            .checked_add(1)
            .ok_or_else(|| wire::invalid("event_sequence_exhausted"))?;
        slot.send(Outbound {
            frame: Frame::Event { seq, event: body },
            written: None,
        });
        self.next_event = seq;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn facts_probe(&self) -> impl Fn() -> usize + use<> {
        let facts = self.events.clone();
        move || facts.capacity()
    }

    // A preview can be replaced; it is deliberately outside the reliable seq.
    fn preview(&self, event: Value) {
        let _ = self.events.try_send(Outbound {
            frame: Frame::Event { seq: 0, event },
            written: None,
        });
    }

    async fn command(&mut self) -> io::Result<Option<Request>> {
        let mut watchdog = tokio::time::interval(Duration::from_millis(75));
        let incoming = loop {
            tokio::select! {
                biased;
                _ = &mut self.writer_closed => return Err(wire::invalid("writer_closed")),
                _ = watchdog.tick() => {
                    if self.write_started.lock().unwrap().is_some_and(|start| start.elapsed() >= WRITE_DEADLINE) {
                        return Err(wire::invalid("write_deadline"));
                    }
                }
                incoming = self.incoming.recv() => break incoming,
            }
        };
        match self.reader_state.load(Ordering::Acquire) {
            READER_BAD_FRAME => {
                return Err(incoming
                    .and_then(Result::err)
                    .unwrap_or_else(|| wire::invalid("invalid_frame")));
            }
            READER_EOF => return Ok(None),
            _ => {}
        }
        if let Some(request) = incoming {
            let request = request?;
            self.validate(&request)?;
            Ok(Some(request))
        } else {
            Ok(None)
        }
    }
}

async fn with_write_deadline<T>(
    operation: impl std::future::Future<Output = io::Result<T>>,
) -> io::Result<T> {
    tokio::time::timeout(WRITE_DEADLINE, operation)
        .await
        .map_err(|_| wire::invalid("write_deadline"))?
}

fn input(id: String, text: String) -> Result<TurnInput, &'static str> {
    if id.len() > 160 || text.len() > 128 * 1024 {
        return Err("input_too_large");
    }
    TurnInput::new(id, text).map_err(|_| "invalid_input")
}

struct AdmittedEdit {
    request: clew::EditRequest,
    desktop_user: bool,
}

fn admit_edit(
    source: Option<&clew::ThreadReadHandle>,
    edit: wire::EditStart,
) -> Result<Result<AdmittedEdit, clew::EditReceipt>, &'static str> {
    let source = source.ok_or("edit_invalid_source")?;
    if let Some(receipt) = source
        .edit_receipt(&edit.operation_id, &edit.input_id)
        .map_err(|error| error.code())?
    {
        return Ok(Err(receipt));
    }
    let draft = source
        .edit_draft(Some(&edit.anchor))
        .map_err(|error| error.code())?
        .ok_or("edit_target_changed")?;
    if edit.text.len() > 128 * 1024
        || edit.retained_indexes.len() + edit.images.len() > clew::user_image::MAX_IMAGES_PER_INPUT
        || (edit.text.trim().is_empty()
            && edit.retained_indexes.is_empty()
            && edit.images.is_empty())
    {
        return Err("edit_invalid_input");
    }
    if edit
        .retained_indexes
        .iter()
        .any(|index| *index >= draft.attachments.len() || draft.unavailable_indexes.contains(index))
        || edit
            .retained_indexes
            .windows(2)
            .any(|pair| pair[0] >= pair[1])
    {
        return Err("edit_attachment_unavailable");
    }
    let images = if edit.images.is_empty() {
        Vec::new()
    } else {
        image_input(edit.input_id.clone(), edit.text.clone(), edit.images)?
            .images()
            .to_vec()
    };
    Ok(Ok(AdmittedEdit {
        desktop_user: edit.desktop_user,
        request: clew::EditRequest {
            anchor: edit.anchor,
            operation_id: edit.operation_id,
            input_id: edit.input_id,
            text: edit.text,
            retained_indexes: edit.retained_indexes,
            images,
            skills: None,
        },
    }))
}

fn edit_receipt_reply(result: Option<clew::EditReceipt>) -> Value {
    match result {
        Some(result) => {
            json!({"status":"committed","operationId":result.operation_id,"inputId":result.input_id,"sequence":result.sequence})
        }
        None => json!({"status":"not_committed"}),
    }
}

fn edit_observation_query(
    handle: Option<&clew::ThreadReadHandle>,
    command: Command,
) -> Result<Value, &'static str> {
    let handle = handle.ok_or("edit_invalid_source")?;
    match command {
        Command::EditInput { anchor } => handle
            .edit_draft(anchor.as_ref())
            .map(|draft| json!(draft))
            .map_err(|error| error.code()),
        Command::EditReceipt {
            operation_id,
            input_id,
        } => handle
            .edit_receipt(&operation_id, &input_id)
            .map(edit_receipt_reply)
            .map_err(|error| error.code()),
        Command::MessageActions => handle
            .snapshot()
            .map(|snapshot| {
                // Paged cold history carries past actions; a long-lived live
                // connection only needs a bounded recent overlay plus its last input.
                let mut actions = snapshot
                    .actions
                    .iter()
                    .rev()
                    .filter(|action| action.fork_cutoff.is_some())
                    .take(64)
                    .collect::<Vec<_>>();
                actions.extend(
                    snapshot
                        .actions
                        .iter()
                        .find(|action| action.edit_input.is_some()),
                );
                json!({"actions":actions})
            })
            .map_err(|_| "edit_storage_unavailable"),
        _ => Err("invalid_edit_command"),
    }
}

fn image_input(
    id: String,
    text: String,
    urls: Vec<wire::WireUserImage>,
) -> Result<TurnInput, &'static str> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use clew::user_image::{
        MAX_IMAGE_BYTES, MAX_IMAGES_PER_INPUT, MAX_INPUT_IMAGE_BYTES, PreparedUserImage,
    };
    if id.len() > 160 || text.len() > 128 * 1024 {
        return Err("input_too_large");
    }
    if urls.is_empty() || urls.len() > MAX_IMAGES_PER_INPUT {
        return Err("image_count_limit");
    }
    let mut total = 0;
    let mut attachments = Vec::with_capacity(urls.len());
    for wire::WireUserImage(url) in urls {
        let (mime, encoded) = if let Some(encoded) = url.strip_prefix("data:image/png;base64,") {
            ("image/png", encoded)
        } else if let Some(encoded) = url.strip_prefix("data:image/jpeg;base64,") {
            ("image/jpeg", encoded)
        } else {
            return Err("invalid_image_attachment");
        };
        if encoded.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 {
            return Err("image_request_too_large");
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| "invalid_image_attachment")?;
        total += bytes.len();
        if bytes.len() > MAX_IMAGE_BYTES || total > MAX_INPUT_IMAGE_BYTES {
            return Err("image_request_too_large");
        }
        let image = PreparedUserImage::from_prepared(&bytes).map_err(|error| error.code())?;
        if image.reference().mime != mime {
            return Err("invalid_image_attachment");
        }
        attachments.push(image);
    }
    TurnInput::with_attachments(id, text, attachments).map_err(|_| "invalid_image_input")
}

fn attach_skill_choices(
    input: TurnInput,
    choices: &[SkillReference],
    session: Option<&SkillsSession>,
) -> Result<TurnInput, &'static str> {
    if choices.is_empty() {
        return Ok(input);
    }
    let mentions = skill_mentions(input.content());
    if choices
        .iter()
        .any(|choice| !mentions.contains(&choice.name))
    {
        return Err("invalid_skill_selection");
    }
    let session = session.ok_or("skill_catalog_unavailable")?;
    let catalog = session.catalog().ok_or("skill_catalog_unavailable")?;
    let selections = choices
        .iter()
        .map(|choice| {
            catalog
                .entries()
                .iter()
                .filter(|entry| entry.enabled && entry.package.name() == choice.name)
                .map(SkillSelection::from_entry)
                .find(|selection| selection.reference_id() == choice.id)
                .ok_or("skill_selection_unavailable")
        })
        .collect::<Result<Vec<_>, _>>()?;
    session
        .validate_selections(&selections)
        .map_err(|_| "skill_selection_unavailable")?;
    Ok(input.with_skills(selections))
}

fn validate_skill_references(choices: &[SkillReference]) -> Result<(), &'static str> {
    if choices.len() > 64
        || choices.iter().any(|choice| {
            choice.id.len() != 64
                || !choice.id.bytes().all(|byte| byte.is_ascii_hexdigit())
                || choice.name.is_empty()
                || choice.name.len() > 180
        })
    {
        return Err("invalid_skill_selection");
    }
    Ok(())
}

/// Owns session assembly; only the idle command loop can change its active
/// SessionPort. A turn borrows the port exclusively and cannot switch models.
pub(super) trait SessionLifecycle<M, T, C> {
    async fn prepare(&mut self) -> Result<SessionPort<M, T, C>, &'static str>;
    fn workspace_skills(&self) -> Result<(SkillsSession, ToolExecutionRuntime), &'static str> {
        Err("skill_catalog_unavailable")
    }
    fn collaboration_view(
        &self,
    ) -> Option<(String, crate::subagent_tools::view::CollaborationView)> {
        None
    }
    fn working_model(&self) -> Option<Value> {
        None
    }
    fn start_title(&mut self, _port: &SessionPort<M, T, C>, _question: &str, _answer: &str) {}
    fn draft_permission_state(&self) -> Result<Value, &'static str> {
        Err("permission_unavailable")
    }
    fn set_draft_permission_mode(
        &mut self,
        _mode: ApprovalMode,
        _version: u64,
    ) -> Result<Value, &'static str> {
        Err("permission_unavailable")
    }

    async fn select_model(
        &mut self,
        _port: &mut Option<SessionPort<M, T, C>>,
        _profile: String,
        _revision: String,
        _reasoning: Option<clew::ReasoningPolicy>,
    ) -> Result<Value, &'static str> {
        Err("model_selection_unsupported")
    }
}

#[cfg(test)]
pub(super) async fn serve<M, T, C, F, Prepare>(
    transport: Transport,
    port: Option<SessionPort<M, T, C>>,
    prepare: F,
) -> io::Result<()>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
    F: FnMut() -> Prepare,
    Prepare: std::future::Future<Output = Result<SessionPort<M, T, C>, &'static str>>,
{
    struct Fixture<F>(F);
    impl<M, T, C, F, Prepare> SessionLifecycle<M, T, C> for Fixture<F>
    where
        F: FnMut() -> Prepare,
        Prepare: std::future::Future<Output = Result<SessionPort<M, T, C>, &'static str>>,
    {
        async fn prepare(&mut self) -> Result<SessionPort<M, T, C>, &'static str> {
            (self.0)().await
        }
    }
    serve_with_lifecycle(transport, port, Fixture(prepare)).await
}

pub(super) async fn serve_with_lifecycle<M, T, C, L>(
    transport: Transport,
    mut port: Option<SessionPort<M, T, C>>,
    mut lifecycle: L,
) -> io::Result<()>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
    L: SessionLifecycle<M, T, C>,
{
    let result = serve_loop(transport, &mut port, &mut lifecycle).await;
    if let Some(shutdown) = port.as_ref().and_then(SessionPort::shutdown_tool_catalog) {
        // Keep the original Close ACK fence; await bounded owned cleanup
        // before the session/process actually goes away (also on EOF/errors).
        shutdown.await;
    }
    result
}

async fn serve_loop<M, T, C, L>(
    mut transport: Transport,
    port: &mut Option<SessionPort<M, T, C>>,
    lifecycle: &mut L,
) -> io::Result<()>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
    L: SessionLifecycle<M, T, C>,
{
    let mut approvals = BTreeMap::new();
    // Eligibility belongs to the original conversation, not to whichever
    // client happens to issue the next Start.
    let mut title_eligible = false;
    let mut workbench = false;
    let mut coordinates_user_queue = false;
    let mut published_result_offer: Option<(String, String)> = None;
    let mut pending_edit: Option<AdmittedEdit> = None;
    let mut check = tokio::time::interval(Duration::from_millis(15));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if let Some(AdmittedEdit {
            request,
            desktop_user,
        }) = pending_edit.take()
        {
            let Some(current) = port.as_mut() else {
                return Ok(());
            };
            transport.files.quiesce().await;
            if let Some((display, _)) = transport.display.as_ref() {
                display.set_manual_input_with_image_capability(
                    (workbench && desktop_user).then(|| request.input_id.clone()),
                    current.tool_image_capability(),
                );
            }
            let result = active(
                &mut transport,
                current,
                TurnRequest::Edit(request),
                &mut approvals,
                lifecycle.collaboration_view(),
            )
            .await;
            if let Some((display, _)) = transport.display.as_ref() {
                display.set_manual_input(None);
            }
            match result? {
                ActiveEnd::Closed => return Ok(()),
                ActiveEnd::Finished { edit, .. } => pending_edit = edit,
            }
            continue;
        }
        if transport.peer.is_some() && transport.initialized {
            transport.publish_peer_signals()?;
            if let Some(handle) = port.as_ref().and_then(SessionPort::thread_read_handle) {
                transport.offer_peer_when_idle(handle.thread_id()).await?;
            }
        }
        let activity = port.as_ref().and_then(SessionPort::command_activity_handle);
        let generation = activity.as_ref().map(|handle| handle.activity());
        let collaboration = port
            .as_ref()
            .and_then(SessionPort::collaboration_activity_handle);
        let collaboration_generation = collaboration.as_ref().map(|inbox| inbox.activity());
        if transport.initialized
            && let Some(current) = port.as_mut()
        {
            // The single writer, not a transport listener, reconciles the
            // worker facts, even when no model is active.
            let _ = current.reconcile_command_activity();
            while let Some(Some(event)) = current.observations().next().now_or_never() {
                if let Some((body, _)) = project(&transport, event, current.turn_model().as_ref()) {
                    transport.enqueue_required(body).await?;
                }
            }
        }
        let auto = transport.initialized
            && !coordinates_user_queue
            && port.as_mut().is_some_and(SessionPort::has_command_followup);
        let result_offer = port.as_ref().and_then(|current| {
            Some((
                current.command_session_id().to_owned(),
                current.collaboration_result_offer()?,
            ))
        });
        if coordinates_user_queue && result_offer != published_result_offer {
            // Unlike direct STDIO, Desktop owns a local durable FIFO that may
            // be writing before its next Start arrives. Offer, never take the
            // idle slot behind its back.
            transport
                .enqueue_required(json!({
                    "type": "collaboration_result_offer",
                    "session": result_offer.as_ref().map(|(session, _)| session),
                    "result_id": result_offer.as_ref().map(|(_, id)| id),
                }))
                .await?;
            published_result_offer = result_offer.clone();
        }
        let collaboration_auto =
            transport.initialized && !coordinates_user_queue && result_offer.is_some();
        let request = tokio::select! {
            biased;
            incoming = transport.command() => incoming?,
            _ = std::future::ready(()), if auto || collaboration_auto => {
                let request = if auto {
                    TurnRequest::CommandCompletion
                } else if let Some(claimed) = port.as_ref().unwrap().claim_collaboration_followup(None) {
                    claimed
                } else {
                    continue;
                };
                let result = active(&mut transport, port.as_mut().unwrap(),
                    request, &mut approvals,
                    lifecycle.collaboration_view()).await?;
                match result {
                    ActiveEnd::Closed => return Ok(()),
                    ActiveEnd::Finished { edit, .. } => pending_edit = edit,
                }
                continue;
            }
            _ = async {
                if let (Some(handle), Some(generation)) = (activity.as_ref(),generation) {
                    handle.changed(generation).await
                } else {
                    std::future::pending::<()>().await
                }
            }, if transport.initialized => continue,
            _ = async {
                collaboration.as_ref().unwrap().changed(collaboration_generation.unwrap()).await;
            }, if transport.initialized && collaboration.is_some() => continue,
            _ = check.tick(), if transport.initialized && port.is_some() => {
                let approval = port.as_ref().and_then(SessionPort::approvals);
                publish_approvals(&transport, approval.as_ref(), &mut approvals)?;
                continue;
            }
        };
        let Some(request) = request else {
            return Ok(());
        };
        match request.command {
            Command::Hello { version } | Command::HelloIdentity { version }
                if !transport.initialized && version == wire::VERSION =>
            {
                let metadata_only = matches!(request.command, Command::HelloIdentity { .. });
                coordinates_user_queue = metadata_only;
                transport.initialized = true;
                let restored = port.as_mut().and_then(SessionPort::take_initial_view);
                title_eligible = crate::conversation_title::eligible(restored.as_ref());
                let restored = restored.filter(|_| !metadata_only).map(|view| {
                    json!({"history_entries":view.history_entries,
                        "conversation":view.conversation.into_iter().map(snapshot_item).collect::<Vec<_>>()})
                });
                let mut response = json!({
                    "version": wire::VERSION, "repo": transport.repo,
                    "thread": transport.thread, "restored": restored,
                });
                if metadata_only
                    && let Some(handle) = port.as_ref().and_then(SessionPort::thread_read_handle)
                {
                    response["committed_bytes"] = json!(handle.committed_byte_length());
                }
                if let Some(working) = lifecycle.working_model() {
                    response["workingModel"] = working;
                }
                if transport.fork_catalog.is_some() {
                    response["conversationFork"] = json!(true);
                    response["editSentInput"] = json!(true);
                }
                if transport.display.is_some() {
                    response["desktopDisplay"] = json!(true);
                    response["desktopBrowserControl"] = json!(true);
                }
                transport.response(request.id, Ok(response))?;
            }
            Command::Close => {
                transport.files.quiesce().await;
                return transport.close(request.id).await;
            }
            _ if !transport.initialized => {
                transport.response(request.id, Err("handshake_required"))?
            }
            Command::EnableDesktopDisplay { manual_only } => {
                let result = transport
                    .display
                    .as_ref()
                    .ok_or("display_unavailable")
                    .and_then(|(display, _)| {
                        let enabled = if manual_only {
                            display.enable_for_workbench()
                        } else {
                            display.enable()
                        };
                        if enabled {
                            workbench = manual_only;
                            Ok(json!({"enabled":true}))
                        } else {
                            Err("display_client_already_bound")
                        }
                    });
                transport.response(request.id, result)?;
            }
            Command::EnablePeerThreads {
                revision,
                roots,
                launch_id,
            } => {
                // Peer collaboration can run in a background writer, before a
                // manual display is attached (or without one). Trust the
                // Desktop launch route and metadata handshake, not display.
                let desktop_host = transport
                    .peer
                    .as_ref()
                    .is_some_and(|peer| peer.control.is_desktop_host());
                let result = if coordinates_user_queue && (desktop_host || workbench) {
                    transport
                        .peer_control()
                        .and_then(|p| p.enable(revision, roots, launch_id))
                        .map(|()| {
                            if let Some(peer) = transport.peer.as_mut() {
                                peer.desktop_bound = true;
                            }
                            json!({"enabled":true})
                        })
                } else {
                    Err("desktop_peer_bridge_unavailable")
                };
                transport.response(request.id, result)?;
            }
            Command::DisablePeerThreads { revision } => {
                let result = transport.disable_peer_threads(revision);
                transport.response(request.id, result)?;
            }
            Command::PeerThreadStatusReply { .. }
            | Command::PeerWorkspaceApprovalDecision { .. }
            | Command::PeerWorkspaceApprovalRegistered { .. } => {
                transport.response(request.id, Err("peer_control_request_stale"))?;
            }
            Command::PeerThreadRouteResult {
                dispatch_id,
                status,
            } => {
                let result = port
                    .as_ref()
                    .and_then(SessionPort::thread_read_handle)
                    .ok_or("peer_source_unavailable")
                    .and_then(|source| {
                        transport.peer_control()?.record_route(
                            source.thread_id(),
                            &dispatch_id,
                            status,
                        )
                    });
                transport.response(request.id, result)?;
            }
            Command::PeerThreadOffer { dispatch_id } => {
                let result = port
                    .as_ref()
                    .and_then(SessionPort::thread_read_handle)
                    .ok_or("peer_target_unavailable")
                    .and_then(|target| {
                        transport.stage_peer_offer(target.thread_id(), &dispatch_id)
                    });
                transport.response(request.id, result)?;
            }
            Command::PeerThreadClaim { dispatch_id } => {
                let claim = (|| {
                    let current = port.as_ref().ok_or("peer_target_unavailable")?;
                    let target = current
                        .thread_read_handle()
                        .ok_or("peer_target_unavailable")?;
                    let peer = transport.peer.as_ref().ok_or("peer_threads_disabled")?;
                    if !coordinates_user_queue || peer.last_offer.as_deref() != Some(&dispatch_id) {
                        return Err("peer_dispatch_not_offered");
                    }
                    peer.control.claim(
                        &dispatch_id,
                        target.thread_id(),
                        current.command_session_id(),
                        current.next_peer_turn_id(),
                    )
                })();
                let (input, claimed) = match claim {
                    Ok(value) => value,
                    Err(status) => {
                        transport
                            .response(request.id, Ok(json!({"accepted":false,"status":status})))?;
                        continue;
                    }
                };
                if let Some(peer) = transport.peer.as_mut() {
                    peer.last_offer = None;
                    peer.offer_requested = true;
                }
                transport.response(
                    request.id,
                    Ok(json!({"accepted":true,"status":"admitted_to_writer"})),
                )?;
                let current = port
                    .as_mut()
                    .expect("same sole writer admitted the Peer Turn");
                if let Some((display, _)) = transport.display.as_ref() {
                    display.set_manual_input(None);
                }
                match active(
                    &mut transport,
                    current,
                    TurnRequest::PeerThread(input, claimed),
                    &mut approvals,
                    lifecycle.collaboration_view(),
                )
                .await?
                {
                    ActiveEnd::Closed => return Ok(()),
                    ActiveEnd::Finished { edit, .. } => pending_edit = edit,
                }
            }
            Command::FileCandidates {
                query,
                include_ignored,
            } => {
                let result = transport.files.poll(query, include_ignored);
                transport.response(request.id, result)?;
            }
            Command::ResumeCommandCompletion { session } => {
                let ready = coordinates_user_queue
                    && port.as_mut().is_some_and(|current| {
                        current.command_session_id() == session && current.has_command_followup()
                    });
                transport.response(request.id, Ok(json!({"accepted":ready})))?;
                if ready {
                    match active(
                        &mut transport,
                        port.as_mut().unwrap(),
                        TurnRequest::CommandCompletion,
                        &mut approvals,
                        lifecycle.collaboration_view(),
                    )
                    .await?
                    {
                        ActiveEnd::Closed => return Ok(()),
                        ActiveEnd::Finished { edit, .. } => pending_edit = edit,
                    }
                }
            }
            Command::ResumeCollaborationResult { session, result_id } => {
                let claimed = coordinates_user_queue
                    .then_some(port.as_ref())
                    .flatten()
                    .filter(|current| current.command_session_id() == session)
                    .and_then(|current| current.claim_collaboration_followup(Some(&result_id)));
                transport.response(request.id, Ok(json!({"accepted":claimed.is_some()})))?;
                if let Some(claimed) = claimed {
                    match active(
                        &mut transport,
                        port.as_mut().unwrap(),
                        claimed,
                        &mut approvals,
                        lifecycle.collaboration_view(),
                    )
                    .await?
                    {
                        ActiveEnd::Closed => return Ok(()),
                        ActiveEnd::Finished { edit, .. } => pending_edit = edit,
                    }
                }
            }
            Command::Ping => transport.response(request.id, Ok(json!({"busy":false})))?,
            observation @ (Command::EditInput { .. }
            | Command::EditReceipt { .. }
            | Command::MessageActions) => {
                let handle = port.as_ref().and_then(SessionPort::thread_read_handle);
                transport.response(
                    request.id,
                    edit_observation_query(handle.as_ref(), observation),
                )?;
            }
            Command::EditStart(edit) => {
                let handle = port.as_ref().and_then(SessionPort::thread_read_handle);
                let result = admit_edit(handle.as_ref(), edit).map(|accepted| match accepted {
                    Ok(edit) => {
                        pending_edit = Some(edit);
                        json!({"accepted":true})
                    }
                    Err(receipt) => {
                        json!({"accepted":true,"receipt":edit_receipt_reply(Some(receipt))})
                    }
                });
                transport.response(request.id, result)?;
            }
            Command::Rewind { request: action } => {
                let result = if let Some(catalog) = transport.fork_catalog.clone() {
                    let live = port.as_ref().and_then(SessionPort::thread_read_handle);
                    let source = live
                        .as_ref()
                        .map(|handle| handle.thread_id().to_owned())
                        .unwrap_or_default();
                    tokio::task::spawn_blocking(move || {
                        clew::rewind::service::handle(&catalog, &source, live.as_ref(), action)
                    })
                    .await
                    .map_err(|_| "rewind_storage_unavailable")
                    .and_then(|r| r.map_err(|e| clew::rewind::service::error_code(&e)))
                } else {
                    Err("rewind_source_unavailable")
                };
                transport.response(request.id, result)?;
            }
            Command::ForkPoints => transport.start_fork(
                request.id,
                port.as_ref().and_then(SessionPort::thread_read_handle),
                ForkRequest::Points,
            )?,
            Command::ForkConversation { target_id, cutoff } => transport.start_fork(
                request.id,
                port.as_ref().and_then(SessionPort::thread_read_handle),
                ForkRequest::Create { target_id, cutoff },
            )?,
            Command::ChildrenView {
                parent,
                child,
                before,
            } => {
                let view = lifecycle.collaboration_view();
                transport.response(
                    request.id,
                    super::children::read(view.as_ref(), &parent, child, before).await,
                )?;
            }
            Command::McpPublishedTools => {
                let tools = port
                    .as_ref()
                    .ok_or("mcp_runtime_unavailable")
                    .map(|port| json!({"tools":port.mcp_published_tools()}));
                transport.response(request.id, tools)?;
            }
            Command::SetSkillPolicy { id, enabled } => {
                transport.response(
                    request.id,
                    set_skill_policy(
                        port.as_ref().and_then(SessionPort::skills_session).as_ref(),
                        &id,
                        enabled,
                    ),
                )?;
            }
            Command::RefreshSkills => {
                // No current owner means there is no session to refresh. Do not
                // discover a transient workspace catalog and claim adoption.
                let context = port
                    .as_ref()
                    .ok_or("skill_catalog_unavailable")
                    .and_then(|port| {
                        Ok((
                            port.skills_session().ok_or("skill_catalog_unavailable")?,
                            port.tool_execution_runtime(),
                        ))
                    });
                let result = match context {
                    Ok((session, runtime)) => refresh_skills(Some(session), &runtime).await,
                    Err(code) => Err(code),
                };
                transport.response(request.id, result)?;
            }
            Command::McpRuntimeStatus => {
                let view = port.as_ref().and_then(SessionPort::mcp_runtime_view);
                transport.response(request.id, mcp_runtime_status(view.as_ref()))?;
            }
            Command::PermissionState => {
                let result = match port.as_ref() {
                    Some(port) => permission_state(port.approvals().as_ref()),
                    None => lifecycle.draft_permission_state(),
                };
                transport.response(request.id, result)?;
            }
            Command::SetPermissionMode { mode, version } => {
                let result = match port.as_ref() {
                    Some(port) => set_permission_mode(
                        port.approvals().as_ref(),
                        &mut approvals,
                        mode,
                        version,
                    ),
                    None => lifecycle.set_draft_permission_mode(mode, version),
                };
                transport.response(request.id, result)?;
            }
            Command::PolicySnapshot
            | Command::ReadPolicyFile { .. }
            | Command::SavePolicyFile { .. }
            | Command::SetPolicyRule { .. }
            | Command::RemovePolicyRule { .. } => {
                let approval = port.as_ref().and_then(SessionPort::approvals);
                transport.response(
                    request.id,
                    manage_policy(approval.as_ref(), request.command),
                )?;
            }
            Command::Approval {
                request_id,
                decision,
            } => {
                let approval = port.as_ref().and_then(SessionPort::approvals);
                transport.response(
                    request.id,
                    answer(approval.as_ref(), &mut approvals, request_id, decision),
                )?;
            }
            Command::SelectModel {
                profile,
                revision,
                reasoning,
            } => {
                if profile.is_empty()
                    || profile.len() > 256
                    || revision.len() > 100
                    || reasoning
                        .as_ref()
                        .and_then(|p| p.effort())
                        .is_some_and(|s| s.len() > 32)
                {
                    transport.response(request.id, Err("invalid_model_choice"))?;
                    continue;
                }
                transport.files.quiesce().await;
                let result = lifecycle
                    .select_model(port, profile, revision, reasoning)
                    .await;
                transport.response(request.id, result)?;
            }
            Command::Compact => {
                let Some(current) = port.as_mut() else {
                    transport.response(request.id, Err("no_conversation_to_compact"))?;
                    continue;
                };
                transport.files.quiesce().await;
                transport.response(request.id, Ok(json!({"accepted":true})))?;
                match active(
                    &mut transport,
                    current,
                    TurnRequest::Compact,
                    &mut approvals,
                    lifecycle.collaboration_view(),
                )
                .await?
                {
                    ActiveEnd::Closed => return Ok(()),
                    ActiveEnd::Finished { edit, .. } => pending_edit = edit,
                }
            }
            start @ (Command::Start { .. } | Command::StartImages { .. }) => {
                let (input_id, text, skills, desktop_user, images) = match start {
                    Command::Start {
                        input_id,
                        text,
                        skills,
                        desktop_user,
                    } => (input_id, text, skills, desktop_user, None),
                    Command::StartImages {
                        input_id,
                        text,
                        skills,
                        desktop_user,
                        images,
                    } => (input_id, text, skills, desktop_user, Some(images)),
                    _ => unreachable!(),
                };
                let manual_input = desktop_user.then(|| input_id.clone());
                // Read/validate the attachment before accepting it, but leave
                // model eligibility to the current turn's prepared adapter.
                let parsed = match images {
                    Some(images) => {
                        tokio::task::spawn_blocking(move || image_input(input_id, text, images))
                            .await
                            .unwrap_or(Err("image_read_failed"))
                    }
                    None => input(input_id, text),
                };
                let input = match parsed {
                    Ok(input) => input,
                    Err(code) => {
                        transport.response(request.id, Err(code))?;
                        continue;
                    }
                };
                transport.files.quiesce().await;
                let input = match prepare_skill_input(
                    input,
                    &skills,
                    if skills.is_empty() {
                        None
                    } else {
                        Some(
                            validate_skill_references(&skills)
                                .and_then(|()| skill_input_context(port.as_ref(), lifecycle)),
                        )
                    },
                )
                .await
                {
                    Ok(input) => input,
                    Err(code) => {
                        transport.response(request.id, Err(code))?;
                        continue;
                    }
                };
                if port.is_none() {
                    match lifecycle.prepare().await {
                        Ok(prepared) => *port = Some(prepared),
                        Err(code) => {
                            transport.response(request.id, Err(code))?;
                            continue;
                        }
                    }
                }
                // Replace preview permissions with this attached session's immutable
                // snapshot. A prior scan cannot outlive Start or carry candidates across policies.
                let source = port.as_ref().and_then(|p| {
                    let repo = clew::RepositoryBinding::new(transport.repo.as_deref()?).ok()?;
                    let src = clew::file_search::FileSearchSource::new(
                        repo,
                        p.effective_permissions_snapshot()?,
                    )
                    .ok()?;
                    Some((src, p.tool_execution_runtime()))
                });
                transport.files = crate::desktop_extensions::FileSuggestions::new(source);
                transport.response(request.id, Ok(json!({"accepted":true})))?;
                if let Some((display, _)) = transport.display.as_ref() {
                    display.set_manual_input_with_image_capability(
                        manual_input,
                        port.as_ref().unwrap().tool_image_capability(),
                    );
                }
                // Retain only the bounded text actually admitted for this
                // Start. No attachments, injected rules or later inputs.
                let question = (title_eligible
                    && workbench
                    && desktop_user
                    && !input.content().trim().is_empty())
                .then(|| crate::conversation_title::bounded(input.content()).to_owned());
                let result = active(
                    &mut transport,
                    port.as_mut().unwrap(),
                    TurnRequest::Steered(input),
                    &mut approvals,
                    lifecycle.collaboration_view(),
                )
                .await;
                if let Some((display, _)) = transport.display.as_ref() {
                    display.set_manual_input(None);
                }
                match result? {
                    ActiveEnd::Closed => return Ok(()),
                    ActiveEnd::Finished {
                        answer: Some(answer),
                        edit,
                    } if title_eligible => {
                        pending_edit = edit;
                        if let Some(question) = question {
                            lifecycle.start_title(
                                port.as_ref().unwrap(),
                                &question,
                                answer.content(),
                            );
                        }
                    }
                    ActiveEnd::Finished { edit, .. } => pending_edit = edit,
                }
            }
            _ => transport.response(request.id, Err("invalid_idle_command"))?,
        }
    }
}

// Extract owned handles before constructing the future. SessionPort contains
// single-writer observers and is Send, not Sync; never retain &SessionPort
// across a supervised discovery await or widen its concurrency contract.
fn skill_input_context<
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
    L: SessionLifecycle<M, T, C>,
>(
    port: Option<&SessionPort<M, T, C>>,
    lifecycle: &L,
) -> Result<(SkillsSession, ToolExecutionRuntime), &'static str> {
    match port {
        Some(port) => Ok((
            port.skills_session().ok_or("skill_catalog_unavailable")?,
            port.tool_execution_runtime(),
        )),
        None => lifecycle.workspace_skills(),
    }
}

async fn prepare_skill_input(
    input: TurnInput,
    choices: &[SkillReference],
    context: Option<Result<(SkillsSession, ToolExecutionRuntime), &'static str>>,
) -> Result<TurnInput, &'static str> {
    let Some(context) = context else {
        return Ok(input);
    };
    let (session, runtime) = context?;
    // Preflight before allocating a fresh history writer or admitting a turn.
    // Active turns do their own refresh at the established agent boundary.
    let refresh = session
        .refresh(
            &runtime,
            "desktop-skill-preflight",
            &TurnCancellation::new(),
            true,
        )
        .await
        .map_err(|_| "skill_catalog_unavailable")?;
    if !matches!(
        refresh,
        SkillRefreshOutcome::Installed | SkillRefreshOutcome::Unchanged
    ) {
        return Err("skill_catalog_unavailable");
    }
    attach_skill_choices(input, choices, Some(&session))
}

enum ActiveEnd {
    Closed,
    // Only a successful regular turn has an answer to pass to the host.
    Finished {
        answer: Option<FinalAnswer>,
        edit: Option<AdmittedEdit>,
    },
}

async fn active<M: Model + Send, T: ToolExecutor, C: Compactor>(
    transport: &mut Transport,
    port: &mut SessionPort<M, T, C>,
    request: TurnRequest,
    approvals: &mut BTreeMap<u64, PendingApproval>,
    collaboration: Option<(String, crate::subagent_tools::view::CollaborationView)>,
) -> io::Result<ActiveEnd> {
    let approval = port.approvals();
    let turn_model = port.turn_model();
    let escape = port.cancel_route();
    let skills_session = port.skills_session();
    let mcp = port.mcp_runtime_view();
    let mcp_tools = port.mcp_published_tools_view();
    let fork_handle = port.thread_read_handle();
    let edit_in_progress = match &request {
        TurnRequest::Edit(edit) => Some((edit.operation_id.clone(), edit.input_id.clone())),
        _ => None,
    };
    let supports_images = port.supports_user_images();
    let peer_turn = match &request {
        TurnRequest::PeerThread(input, target) => {
            Some((input.dispatch_id().to_owned(), target.clone()))
        }
        _ => None,
    };
    let peer_controller = transport.peer_control().ok();
    let command_completion = matches!(request, TurnRequest::CommandCompletion);
    let (turn, events, steer, running) = port.start(request);
    let mut turn = Box::pin(turn);
    let mut check = tokio::time::interval(Duration::from_millis(15));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let writer = transport.events.clone();
    let mut completion = None;
    let mut finished_answer = None;
    let mut pending_edit = None;
    let mut reviews = std::collections::BTreeMap::new();
    let mut display_pending = BTreeMap::<u64, (bool, oneshot::Sender<DesktopReply>)>::new();
    // Only this turn consumes display requests. Temporarily move the receiver
    // out so the select can still serve control traffic from the same pipe.
    let mut display = transport.display.take();
    // One trusted Start identity for the active task. It is never derived
    // from provider output, renderer navigation or the browser's contents.
    let manual_input = display.as_ref().and_then(|(owner, _)| owner.manual_input());
    let tagged = |mut body: Value| {
        if body["type"] == "turn_result"
            && let Some(handle) = &fork_handle
        {
            body["committed_bytes"] = json!(handle.committed_byte_length());
        }
        if command_completion
            && matches!(body["type"].as_str(), Some("turn_started" | "turn_result"))
        {
            body["trigger"] = json!("command_completion");
        }
        if let Some(id) = manual_input.as_ref()
            && matches!(
                body["type"].as_str(),
                Some(
                    "turn_started"
                        | "turn_cancelled"
                        | "turn_finishing"
                        | "turn_result"
                        | "desktop_browser_request"
                        | "desktop_display_request"
                )
            )
        {
            body["task_input_id"] = json!(id);
        }
        body
    };
    let result = async {
    // At most one fact lives outside the bounded writer queue on this side
    // of the projection, and only while waiting for a writer slot.
    let mut pending: Option<(Value, bool)> = None;
    loop {
        if pending.is_none() && completion.is_some() {
            match events.next().now_or_never() {
                Some(Some(event)) => pending = project(transport, event, turn_model.as_ref()),
                _ => {
                    publish_approvals(transport, approval.as_ref(), approvals)?;
                    let complete = completion.take().unwrap();
                    let mut body = completed_with_model_preparation(&complete, turn_model.as_ref());
                    if let (Some(control), Some((id, target))) = (&peer_controller, &peer_turn) {
                        let (status, summary) = match &complete {
                            TurnCompletion::Regular(Ok(answer)) => (crate::peer_thread_journal::TerminalStatus::Completed,
                                crate::peer_threads::bounded_summary(answer.content())),
                            TurnCompletion::Regular(Err(TurnError::Cancelled)) => (crate::peer_thread_journal::TerminalStatus::Cancelled, String::new()),
                            _ => (crate::peer_thread_journal::TerminalStatus::Failed, String::new()),
                        };
                        let result = crate::peer_thread_journal::TerminalResult { status, summary };
                        let expected = match status {
                            crate::peer_thread_journal::TerminalStatus::Completed => "completed",
                            crate::peer_thread_journal::TerminalStatus::Failed => "failed",
                            crate::peer_thread_journal::TerminalStatus::Cancelled => "cancelled",
                        };
                        let durable = fork_handle.as_ref().and_then(|handle|
                            handle.peer_dispatch_terminal(id, &target.session_id, target.turn_id).ok().flatten());
                        let recorded = durable == Some(expected) && control.complete(id, target, result).is_ok();
                        body["trigger"] = json!("peer_thread");
                        body["peer_dispatch_id"] = json!(id);
                        body["peer_result_recorded"] = json!(recorded);
                    }
                    pending = Some((body, true));
                    if let TurnCompletion::Regular(Ok(completed_answer)) = complete {
                        finished_answer = Some(completed_answer);
                    }
                }
            }
            if pending.is_none() {
                // A coalescible preview may be emitted before the terminal.
                continue;
            }
        }
        if let Some((body, terminal)) = pending.take() {
            match writer.try_reserve() {
                Ok(slot) => {
                    transport.commit_fact(slot, tagged(body))?;
                    if terminal {
                        return Ok(ActiveEnd::Finished { answer: finished_answer, edit: pending_edit.take() });
                    }
                }
                Err(mpsc::error::TrySendError::Full(_)) => {
                    pending = Some((body, terminal));
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    return Err(wire::invalid("writer_closed"));
                }
            }
        }

        if pending.is_none() { transport.publish_peer_signals()?; }
        let waiting_for_space = pending.is_some() || writer.capacity() == 0;
        tokio::select! {
            // Even at capacity, keep checking cancellation, approvals and
            // transport health. Never wait with an owned response/Ask slot.
            request = transport.command() => {
                let Some(request) = request? else {
                    if peer_controller.as_ref().is_some_and(|control| control.enabled()) {
                        running.cancel_on_close();
                    }
                    return Ok(ActiveEnd::Closed);
                };
                let result = match request.command {
                    Command::FileCandidates {query,..} => Ok(json!({"items":[],"status":if query.is_empty(){"empty"}else{"deferred"}})),
                    Command::Ping => Ok(json!({"busy":true})),
                    Command::ResumeCommandCompletion { .. } | Command::ResumeCollaborationResult { .. } => Ok(json!({"accepted":false})) ,
                    Command::PeerThreadClaim { .. } => Ok(json!({"accepted":false,"status":"target_busy"})),
                    Command::PeerThreadOffer { dispatch_id } => fork_handle.as_ref().ok_or("peer_target_unavailable")
                        .and_then(|target| transport.stage_peer_offer(target.thread_id(), &dispatch_id)),
                    Command::PeerThreadRouteResult { dispatch_id, status } => fork_handle.as_ref().ok_or("peer_source_unavailable")
                        .and_then(|source| transport.peer_control()?.record_route(source.thread_id(), &dispatch_id, status)),
                    Command::EnablePeerThreads { .. } if !transport.peer.as_ref().is_some_and(|peer| peer.desktop_bound)
                        => Err("desktop_peer_bridge_unavailable"),
                    Command::EnablePeerThreads { revision, roots, launch_id } => peer_controller.as_ref()
                        .ok_or("peer_threads_disabled").and_then(|control| control.enable(revision, roots, launch_id))
                        .map(|()| json!({"enabled":true})),
                    Command::DisablePeerThreads { revision } => transport.disable_peer_threads(revision),
                    Command::PeerThreadStatusReply { request_id, states } => transport.peer_control()
                        .and_then(|control| control.statuses_reply(&request_id, states)),
                    Command::PeerWorkspaceApprovalDecision { request_id, approve } => fork_handle.as_ref()
                        .ok_or("peer_source_unavailable")
                        .and_then(|source| transport.peer_control()?.workspace_decision(source.thread_id(), &request_id, approve)),
                    Command::PeerWorkspaceApprovalRegistered { request_id, revision } => fork_handle.as_ref()
                        .ok_or("peer_source_unavailable")
                        .and_then(|source| transport.peer_control()?.workspace_registered(source.thread_id(), &request_id, revision)),
                    Command::Rewind { .. } => Err("rewind_source_busy"),
                    Command::ForkPoints => {
                        transport.start_fork(request.id, fork_handle.clone(), ForkRequest::Points)?;
                        continue;
                    }
                    Command::ForkConversation { target_id, cutoff: Some(cutoff) } => {
                        transport.start_fork(request.id, fork_handle.clone(),
                            ForkRequest::Create { target_id, cutoff: Some(cutoff) })?;
                        continue;
                    }
                    Command::ForkConversation { target_id, cutoff: None } => {
                        transport.start_fork(request.id, fork_handle.clone(),
                            ForkRequest::ReadLatestReceipt { target_id })?;
                        continue;
                    }
                    Command::Close => {
                        if peer_controller.as_ref().is_some_and(|control| control.enabled()) {
                            running.cancel_on_close();
                        }
                        // Stop the active producer first, then fence facts
                        // which already exist. All draining and the final
                        // physical Close ACK share one deadline.
                        drop(turn);
                        with_write_deadline(async {
                            if let Some((body, _)) = pending.take() {
                                transport.enqueue_required(tagged(body)).await?;
                            }
                            while let Some(Some(event)) = events.next().now_or_never() {
                                if let Projection::Required(body) = event_data(event, turn_model.as_ref()) {
                                    transport.enqueue_required(tagged(body)).await?;
                                }
                            }
                            if let Some(result) = completion.take() {
                                transport.enqueue_required(tagged(completed_with_model_preparation(&result, turn_model.as_ref()))).await?;
                            }
                            transport.close_fence(request.id).await
                        }).await?;
                        return Ok(ActiveEnd::Closed);
                    }
                    Command::EditReceipt { operation_id, input_id } => {
                        let belongs = edit_in_progress.as_ref().is_some_and(|(op, input)| op == &operation_id && input == &input_id)
                            || pending_edit.as_ref().is_some_and(|edit: &AdmittedEdit| edit.request.operation_id == operation_id && edit.request.input_id == input_id);
                        edit_observation_query(fork_handle.as_ref(), Command::EditReceipt { operation_id, input_id })
                            .map(|value| if belongs && value["status"] == "not_committed" { json!({"status":"unknown"}) } else { value })
                    }
                    observation @ (Command::EditInput{..} | Command::MessageActions) =>
                        edit_observation_query(fork_handle.as_ref(), observation),
                    Command::EditStart(edit) => {
                        if pending_edit.is_some() {
                            Err("edit_pending_turn")
                        } else {
                            admit_edit(fork_handle.as_ref(), edit).and_then(|admission| match admission {
                                Err(receipt) => Ok(json!({"accepted":true,"receipt":edit_receipt_reply(Some(receipt))})),
                                Ok(edit) => {
                                    if !supports_images && (!edit.request.retained_indexes.is_empty() || !edit.request.images.is_empty()) {
                                        return Err("model_images_unsupported");
                                    }
                                    if edit_in_progress.as_ref().is_some_and(|(op, _)| op == &edit.request.operation_id) {
                                        return Err("edit_pending_turn");
                                    }
                                    if let Some(turn) = steer.active_turn_id() {
                                        interrupt(&steer, &escape, turn.value())?;
                                    } else if completion.is_none() && finished_answer.is_none() {
                                        return Err("edit_pending_turn");
                                    }
                                    pending_edit = Some(edit);
                                    Ok(json!({"accepted":true,"stopping":true}))
                                }
                            })
                        }
                    }
                    Command::Steer { .. } | Command::SteerImages { .. } if pending_edit.is_some() => Err("edit_pending_turn"),
                    Command::Steer {turn,input_id,text,skills} => input_for_turn(&steer, turn, input(input_id, text), &skills, skills_session.as_ref()),
                    Command::SteerImages {turn,input_id,text,skills,images} => {
                        let prepared = tokio::task::spawn_blocking(move || image_input(input_id,text,images))
                            .await.unwrap_or(Err("invalid_image_attachment"));
                        input_for_turn(&steer, turn, prepared, &skills, skills_session.as_ref())
                    },
                    Command::Interrupt {turn} => {
                        let mut result = interrupt(&steer, &escape, turn);
                        if let Ok(body) = &mut result
                            && let (Some(control), Some(source)) = (&peer_controller, &fork_handle)
                            && control.enabled()
                        {
                            let suspended = control.suspend(source.thread_id(), crate::peer_thread_journal::SuspendReason::Stopped);
                            body["peer_dispatches"] = json!(if suspended.is_ok() {"suspended"} else {"suspension_unconfirmed"});
                        }
                        result
                    },
                    Command::PermissionState => permission_state(approval.as_ref()),
                    Command::McpRuntimeStatus => mcp_runtime_status(mcp.as_ref()),
                    Command::ChildrenView {parent,child,before} => super::children::read(collaboration.as_ref(),&parent,child,before).await,
                    Command::McpPublishedTools => mcp_tools.as_ref().map(|view| json!({"tools":view()})).ok_or("mcp_runtime_unavailable"),
                    Command::RefreshSkills => skills_session.as_ref().map(|session| {session.request_refresh(); json!({"status":"queued"})}).ok_or("skill_catalog_unavailable"),
                    Command::SetSkillPolicy { id, enabled } => set_skill_policy(skills_session.as_ref(), &id, enabled),
                    Command::SetPermissionMode { mode, version } =>
                        set_permission_mode(approval.as_ref(), approvals, mode, version),
                    command @ (Command::PolicySnapshot | Command::ReadPolicyFile { .. } | Command::SavePolicyFile { .. } | Command::SetPolicyRule { .. } | Command::RemovePolicyRule { .. }) =>
                        manage_policy(approval.as_ref(), command),
                    Command::Approval {request_id,decision} =>
                        answer(approval.as_ref(), approvals, request_id, decision),
                    Command::DesktopDisplayReply {request_id, outcome} =>
                        answer_display(&mut display_pending, request_id, false, DesktopReply::Display(outcome)),
                    Command::DesktopBrowserReply {request_id, outcome, capture_png} =>
                        answer_display(&mut display_pending, request_id, true, DesktopReply::Browser { outcome, png: capture_png }),
                    Command::Start { .. } | Command::StartImages { .. } | Command::SelectModel { .. } | Command::Compact => Err("turn_busy"),
                    _ => Err("invalid_active_command"),
                };
                transport.response(request.id,result)?;
            }
            slot = writer.reserve(), if waiting_for_space => {
                // Only this task produces facts/previews. Releasing the permit
                // wakes the loop into the same single-producer enqueue point.
                drop(slot.map_err(|_| wire::invalid("writer_closed"))?);
            }
            _ = check.tick() => {
                publish_approvals(transport,approval.as_ref(),approvals)?;
                if !waiting_for_space {
                    for request in approval.as_ref().map(ApprovalPort::pending).unwrap_or_default() {
                        if reviews.get(&request.request_id)==Some(&request.mode) { continue; }
                        if let Ok(slot)=writer.try_reserve() {
                            transport.commit_fact(slot,json!({"type":"tool_review","thread":request.identity.thread_id,"session":request.identity.session_id,"turn":request.identity.turn,"step":request.identity.step,"call":request.identity.call_id,"mode":request.mode}))?;
                            reviews.insert(request.request_id,request.mode);
                        }
                    }
                }
            },
            event = events.next(), if !waiting_for_space => {
                if let Some(event) = event { pending = project(transport, event, turn_model.as_ref()); }
            }
            request = async { display.as_mut().unwrap().1.recv().await }, if display.is_some() && !waiting_for_space && completion.is_none() => {
                if let Some(request) = request {
                    display_pending.retain(|_, (_, reply)| !reply.is_closed());
                    if !request.reply.is_closed() && steer.active_turn_id().is_some_and(|turn| request.body["turn"] == turn.value()) {
                        if display_pending.len() >= 8 {
                            let _ = request.reply.send(if request.browser {DesktopReply::Browser { outcome: json!({"status":"busy"}), png: None }} else {DesktopReply::Display(DisplayOutcome::ClientUnavailable)});
                        } else {
                            display_pending.insert(request.id, (request.browser, request.reply));
                            pending = Some((request.body, false));
                        }
                    }
                }
            }
            result = &mut turn, if !waiting_for_space && completion.is_none() => {
                completion = Some(result);
            }
        }
    }
    }.await;
    if !matches!(&result, Ok(ActiveEnd::Finished { .. }))
        && let (Some(control), Some(source)) = (&peer_controller, &fork_handle)
        && control.enabled()
    {
        running.cancel_on_close();
        if let Err(code) = control.suspend(
            source.thread_id(),
            crate::peer_thread_journal::SuspendReason::TargetUnavailable,
        ) {
            tracing::warn!(%code, "Peer dispatch suspension could not be confirmed at writer exit");
        }
    }
    transport.display = display;
    result
}

fn answer_display(
    pending: &mut BTreeMap<u64, (bool, oneshot::Sender<DesktopReply>)>,
    id: u64,
    browser: bool,
    value: DesktopReply,
) -> Result<Value, &'static str> {
    if pending
        .get(&id)
        .is_none_or(|(request_is_browser, _)| *request_is_browser != browser)
    {
        return Err("display_request_expired");
    }
    pending
        .remove(&id)
        .and_then(|(_, reply)| reply.send(value).ok())
        .map(|_| json!({"received":true}))
        .ok_or("display_request_expired")
}

fn input_for_turn(
    steer: &crate::application_host::SteerPort,
    turn: u64,
    prepared: Result<TurnInput, &'static str>,
    choices: &[SkillReference],
    skills_session: Option<&SkillsSession>,
) -> Result<Value, &'static str> {
    let active = steer
        .active_turn_id()
        .filter(|active| active.value() == turn)
        .ok_or("turn_mismatch")?;
    validate_skill_references(choices)?;
    if !choices.is_empty() && skills_session.is_some_and(SkillsSession::needs_refresh) {
        // The active command loop must remain responsive to approval and interrupt.
        // It cannot wait for discovery while a turn holds the relevant workers.
        return Err("skill_catalog_unavailable");
    }
    let input = attach_skill_choices(prepared?, choices, skills_session)?;
    steer.steer(active, input).map_err(|error| match error {
        clew::SteerError::ImagesUnsupported => "model_images_unsupported",
        clew::SteerError::TurnImageBudgetExceeded => "turn_image_budget_exceeded",
        _ => "steer_rejected",
    })?;
    Ok(json!({"accepted":true}))
}

fn interrupt(
    steer: &crate::application_host::SteerPort,
    escape: &EscapePort,
    turn: u64,
) -> Result<Value, &'static str> {
    if !steer.active_turn_id().is_some_and(|id| id.value() == turn) {
        return Err("turn_mismatch");
    }
    if !escape.interrupt_if_no_ask() {
        return Err("approval_pending_or_turn_closed");
    }
    Ok(json!({"accepted":true}))
}

struct PendingApproval {
    request: ApprovalRequest,
    delivery: Option<(tokio::time::Instant, oneshot::Receiver<()>)>,
    invalidated: bool,
}

pub(super) fn permission_view((mode, version, auto_available): (ApprovalMode, u64, bool)) -> Value {
    json!({"mode":mode,"version":version,"autoAvailable":auto_available})
}

fn manage_policy(approval: Option<&ApprovalPort>, command: Command) -> Result<Value, &'static str> {
    let approval = approval.ok_or("policy_unavailable")?;
    match command {
        Command::SetPolicyRule { id, enabled } => approval
            .set_rule_enabled(&id, enabled)
            .map_err(|_| "policy_save_failed")?,
        Command::RemovePolicyRule { id } => approval
            .remove_rule(&id)
            .map_err(|_| "policy_save_failed")?,
        Command::ReadPolicyFile { name } => {
            return Ok(match approval.read_policy_file(&name) {
                Ok(file) => json!({"file":file}),
                Err(problem) => json!({"problem":problem}),
            });
        }
        Command::SavePolicyFile {
            name,
            revision,
            content,
        } => {
            if let Err(problem) = approval.save_policy_file(&name, &revision, &content) {
                return Ok(json!({"problem":problem}));
            }
            return Ok(json!({"snapshot":approval.policy_snapshot()}));
        }
        Command::PolicySnapshot => {}
        _ => return Err("invalid_policy_action"),
    }
    approval
        .policy_snapshot()
        .map(|snapshot| json!(snapshot))
        .ok_or("policy_unavailable")
}

fn permission_state(approval: Option<&ApprovalPort>) -> Result<Value, &'static str> {
    approval
        .map(|approval| permission_view(approval.mode_status()))
        .ok_or("permission_unavailable")
}

fn set_skill_policy(
    session: Option<&SkillsSession>,
    id: &str,
    enabled: bool,
) -> Result<Value, &'static str> {
    let session = session.ok_or("skill_catalog_unavailable")?;
    let catalog = session
        .display_catalog()
        .or_else(|| session.catalog())
        .ok_or("skill_catalog_unavailable")?;
    let selection = catalog
        .entries()
        .iter()
        .map(SkillSelection::from_entry)
        .find(|s| s.reference_id() == id)
        .ok_or("skill_selection_unavailable")?;
    session.set_enabled(selection.id, enabled);
    Ok(json!({"status":"queued"}))
}
async fn refresh_skills(
    session: Option<SkillsSession>,
    runtime: &ToolExecutionRuntime,
) -> Result<Value, &'static str> {
    let session = session.ok_or("skill_catalog_unavailable")?;
    session.request_refresh();
    let status = match session
        .refresh(
            runtime,
            "desktop-manual-skills",
            &TurnCancellation::new(),
            true,
        )
        .await
    {
        Ok(SkillRefreshOutcome::Installed | SkillRefreshOutcome::Unchanged) => "refreshed",
        Ok(SkillRefreshOutcome::Deferred | SkillRefreshOutcome::Superseded) => "queued",
        _ => return Err("skill_catalog_unavailable"),
    };
    Ok(json!({"status":status}))
}

fn mcp_runtime_status(view: Option<&clew::mcp::McpRuntimeView>) -> Result<Value, &'static str> {
    let view = view.ok_or("mcp_runtime_unavailable")?;
    serde_json::to_value(view()).map_err(|_| "mcp_runtime_unavailable")
}

fn set_permission_mode(
    approval: Option<&ApprovalPort>,
    sent: &mut BTreeMap<u64, PendingApproval>,
    mode: ApprovalMode,
    version: u64,
) -> Result<Value, &'static str> {
    let approval = approval.ok_or("permission_unavailable")?;
    let status = approval.set_mode_at_version(mode, version)?;
    if status.1 != version {
        for old in sent
            .values_mut()
            .filter(|old| old.request.version < status.1)
        {
            old.invalidated = true;
        }
    }
    Ok(permission_view(status))
}

fn publish_approvals(
    transport: &Transport,
    approval: Option<&ApprovalPort>,
    sent: &mut BTreeMap<u64, PendingApproval>,
) -> io::Result<()> {
    // Put withdrawals behind the original cards on the same lane. When the
    // lane is full the next tick retries without blocking approval replies.
    while let Some(request_id) = sent
        .iter()
        .find_map(|(id, old)| old.invalidated.then_some(*id))
    {
        let slot = match transport.approvals.try_reserve() {
            Ok(slot) => slot,
            Err(mpsc::error::TrySendError::Full(_)) => return Ok(()),
            Err(mpsc::error::TrySendError::Closed(_)) => {
                return Err(wire::invalid("writer_closed"));
            }
        };
        slot.send(Outbound {
            frame: Frame::ApprovalInvalidated { request_id },
            written: None,
        });
        sent.remove(&request_id);
    }
    let Some(approval) = approval else {
        return Ok(());
    };
    let pending = approval.pending();
    sent.retain(|_, old| pending.contains(&old.request));
    for old in sent.values_mut() {
        if let Some((deadline, written)) = old.delivery.as_mut() {
            match written.try_recv() {
                Ok(()) => old.delivery = None,
                Err(oneshot::error::TryRecvError::Empty)
                    if tokio::time::Instant::now() < *deadline => {}
                Err(_) => {
                    let _ = approval.respond(&old.request, Decision::Abort);
                    return Err(wire::invalid("approval_delivery_failed"));
                }
            }
        }
    }
    for request in pending.into_iter().filter(|r| r.mode == ApprovalMode::Ask) {
        if sent.contains_key(&request.request_id) {
            continue;
        }
        let action = &request.action;
        let scope = action.permission_scope().map(|scope| json!({"readwrite":scope.readwrite,"network":scope.network,"unrestricted":scope.unrestricted}));
        let view = json!({"request_id":request.request_id,"thread_id":request.identity.thread_id,
            "session_id":request.identity.session_id,"turn":request.identity.turn,"step":request.identity.step,
            "call":request.identity.call_id,"tool":action.tool_name(),"arguments": action.arguments(),
            "reason":action.reason(),"command_policy_reason":action.command_policy_reason(),
            "additional_permissions":action.additional_permissions(),"scope":scope,
            "persistent_prefix":action.persistent_prefix(),"forced_ask":request.forced_ask});
        let (written, received) = oneshot::channel();
        let failure = if view.to_string().len() > 512 * 1024 {
            Some("approval_details_too_large")
        } else {
            transport
                .approvals
                .try_send(Outbound {
                    frame: Frame::Approval { request: view },
                    written: Some(written),
                })
                .err()
                .map(|_| "approval_transport_overloaded")
        };
        if let Some(reason) = failure {
            let _ = approval.respond(&request, Decision::Abort);
            transport
                .control
                .try_send(Outbound {
                    frame: Frame::ApprovalFailed {
                        request_id: request.request_id,
                        reason: reason.into(),
                    },
                    written: None,
                })
                .map_err(|_| wire::invalid(reason))?;
        } else {
            sent.insert(
                request.request_id,
                PendingApproval {
                    request,
                    delivery: Some((tokio::time::Instant::now() + WRITE_DEADLINE, received)),
                    invalidated: false,
                },
            );
        }
    }
    Ok(())
}

fn answer(
    approval: Option<&ApprovalPort>,
    sent: &mut BTreeMap<u64, PendingApproval>,
    id: u64,
    decision: HumanDecision,
) -> Result<Value, &'static str> {
    let pending = sent.get_mut(&id).ok_or("unknown_approval")?;
    if pending.invalidated {
        return Err("stale_approval");
    }
    if let Some((deadline, written)) = pending.delivery.as_mut() {
        if tokio::time::Instant::now() >= *deadline {
            return Err("approval_delivery_expired");
        }
        match written.try_recv() {
            Ok(()) => pending.delivery = None,
            Err(_) => return Err("approval_not_delivered"),
        }
    }
    let request = &sent.get(&id).expect("checked above").request;
    let approval = approval.ok_or("approval_unavailable")?;
    match decision {
        HumanDecision::Persistent => {
            approval
                .respond_persistent(request)
                .map_err(|error| match error {
                    clew::approvals::ApprovalError::RuleWriteFailed { message }
                        if message.contains("default.rules") =>
                    {
                        "policy_default_rules_invalid"
                    }
                    clew::approvals::ApprovalError::Forbidden => "policy_command_forbidden",
                    _ => "policy_save_failed",
                })?
        }
        HumanDecision::Session if request.forced_ask => {
            return Err("session_approval_not_available");
        }
        decision => {
            let decision = match decision {
                HumanDecision::Once => Decision::Approved,
                HumanDecision::Session => Decision::ApprovedForSession,
                HumanDecision::Deny => Decision::Denied,
                HumanDecision::Abort => Decision::Abort,
                HumanDecision::Persistent => unreachable!(),
            };
            approval
                .respond(request, decision)
                .map_err(|_| "stale_approval")?;
        }
    }
    sent.remove(&id);
    Ok(json!({"accepted":true}))
}

enum Projection {
    Required(Value),
    Preview(Value),
}

fn project(
    transport: &Transport,
    event: RunObservation,
    turn_model: Option<&crate::turn_model::TurnModelState>,
) -> Option<(Value, bool)> {
    match event_data(event, turn_model) {
        Projection::Required(body) => Some((body, false)),
        Projection::Preview(body) => {
            transport.preview(body);
            None
        }
    }
}

// A narrow presentation-only projection. Never serialize the full TraceEvent,
// request, history, configuration, or provider-usage record here.
fn context_projection(
    tokens: u64,
    input_capacity_tokens: u64,
    threshold_tokens: u64,
    source: ContextTokenSource,
) -> Option<Value> {
    const MAX_EXACT_JS_INTEGER: u64 = (1 << 53) - 1;
    if tokens > MAX_EXACT_JS_INTEGER
        || input_capacity_tokens > MAX_EXACT_JS_INTEGER
        || threshold_tokens == 0
        || threshold_tokens > input_capacity_tokens
    {
        return None;
    }
    Some(json!({
        "tokens": tokens,
        "input_capacity_tokens": input_capacity_tokens,
        "auto_compact_limit_tokens": threshold_tokens,
        "source": match source {
            ContextTokenSource::Estimated => "estimated",
            ContextTokenSource::Hybrid => "hybrid",
        },
    }))
}

fn event_data(
    event: RunObservation,
    turn_model: Option<&crate::turn_model::TurnModelState>,
) -> Projection {
    use Projection::{Preview, Required};
    match event {
        RunObservation::SessionNotice { message } => {
            Required(json!({"type":"session_notice", "message":message}))
        }
        RunObservation::HookNotice { notice } => {
            Required(json!({"type":"hook_notice", "event":notice.event, "message":notice.message}))
        }
        RunObservation::CommandActivity { activity } => {
            Required(super::activity::command_activity(&activity))
        }
        RunObservation::ContentSnapshot { scope, text } => {
            Preview(json!({"type":"preview","turn":scope.turn_id.value(),"text":text}))
        }
        RunObservation::ProcessSnapshot { scope, messages } => Preview(
            json!({"type":"process_preview","turn":scope.turn_id.value(),
            "items":messages.into_iter().map(|m| json!({"index":m.output_index,"content":m.content})).collect::<Vec<_>>()}),
        ),
        RunObservation::ContentStarted(scope) => Required(
            json!({"type":"preview_started","turn":scope.turn_id.value(),"step":scope.step_id.value(),"attempt":scope.attempt}),
        ),
        RunObservation::ContentWithdrawn(scope) => Required(
            json!({"type":"preview_withdrawn","turn":scope.turn_id.value(),"step":scope.step_id.value(),"attempt":scope.attempt}),
        ),
        RunObservation::TurnFinishing {
            thread_id,
            session_id,
            turn_id,
        } => Required(
            json!({"type":"turn_finishing","thread":thread_id.as_str(),"session":session_id.as_str(),"turn":turn_id.value()}),
        ),
        RunObservation::UserInputEdited {
            thread_id,
            session_id,
            turn_id,
            receipt,
            ..
        } => Required(json!({
            "type":"edit_committed","thread":thread_id.as_str(),"session":session_id.as_str(),
            "turn":turn_id.value(),"operationId":receipt.operation_id,"inputId":receipt.input_id,
            "sequence":receipt.sequence
        })),
        RunObservation::UserInputEditRejected {
            thread_id,
            session_id,
            operation_id,
            input_id,
            code,
            unknown,
        } => Required(json!({
            "type":"edit_failed","thread":thread_id.as_str(),"session":session_id.as_str(),
            "operationId":operation_id,"inputId":input_id,
            "status":if unknown {"unknown"} else {"not_committed"},"code":code
        })),
        RunObservation::PeerThreadMessage {
            thread_id,
            session_id,
            turn_id,
            input,
        } => Required(
            json!({"type":"peer_thread_message","thread":thread_id.as_str(),"session":session_id.as_str(),
                "turn":turn_id.value(),"id":input.dispatch_id(),"text":input.body(),"source_thread_id":input.source_thread_id(),
                "source_title":input.source_title(),"source_workspace":input.source_workspace(),"is_result":input.is_result()}),
        ),
        RunObservation::UserMessageRecorded {
            thread_id,
            session_id,
            turn_id,
            input_id,
            content,
            attachments,
        } => {
            let mut value = json!({"type":"input_recorded","thread":thread_id.as_str(),"session":session_id.as_str(),"turn":turn_id.value(),"input_id":input_id,"content":content});
            if !attachments.is_empty() {
                value["attachments"] = json!(attachments);
            }
            Required(value)
        }
        RunObservation::AssistantMessageCommitted {
            thread_id,
            session_id,
            turn_id,
            step_id,
            content,
        } => Required(
            json!({"type":"assistant_committed","thread":thread_id.as_str(),"session":session_id.as_str(),"turn":turn_id.value(),"step":step_id.value(),"content":content}),
        ),
        RunObservation::AssistantProcessMessageCommitted {
            thread_id,
            session_id,
            turn_id,
            step_id,
            message_id,
            content,
        } => Required(
            json!({"type":"assistant_process_committed","thread":thread_id.as_str(),"session":session_id.as_str(),"turn":turn_id.value(),"step":step_id.value(),"message_id":message_id,"content":content}),
        ),
        RunObservation::Trace(record) => {
            let name = match record.event() {
                TraceEvent::TurnStarted { .. } => "turn_started",
                TraceEvent::TurnCompleted => "turn_completed",
                TraceEvent::TurnCancelled => "turn_cancelled",
                TraceEvent::TurnFailed { .. } => "turn_failed",
                TraceEvent::CallRecorded { .. } => "call_recorded",
                TraceEvent::OutputRecorded { .. } => "output_recorded",
                TraceEvent::SkillsLoaded { .. } => "skills_loaded",
                TraceEvent::ModelRequested { .. } => "model_requested",
                TraceEvent::ModelWaitThresholdReached { .. } => "model_wait_threshold",
                TraceEvent::ModelRetryScheduled { .. } => "model_retry_scheduled",
                TraceEvent::ModelRetryStarted { .. } => "model_retry_started",
                TraceEvent::ModelReturnedToolCalls { .. } => "model_returned_tool_calls",
                TraceEvent::ModelReturnedFinalAnswer => "model_returned_final_answer",
                TraceEvent::ModelUsageMeasured { .. } => "model_usage_measured",
                TraceEvent::ModelFailed { .. } => "model_failed",
                TraceEvent::ContextTokensMeasured { .. } => "context_tokens_measured",
                TraceEvent::ContextLimitReached { .. } => "context_limit",
                TraceEvent::ContextTokenLimitReached { .. } => "context_token_limit",
                TraceEvent::CompactionStarted { .. } => "compaction_started",
                TraceEvent::CompactionWaitThresholdReached { .. } => "compaction_wait_threshold",
                TraceEvent::CompactionRetryScheduled { .. } => "compaction_retry_scheduled",
                TraceEvent::CompactionRetryStarted { .. } => "compaction_retry_started",
                TraceEvent::CompactionSucceeded { .. } => "compaction_succeeded",
                TraceEvent::CompactionFailed { .. } => "compaction_failed",
                TraceEvent::CallIdAllocated { .. } => "call_id_allocated",
                TraceEvent::ToolQueued { .. } => "tool_queued",
                TraceEvent::ToolAdmitted { .. } => "tool_admitted",
                TraceEvent::ToolStarted { .. } => "tool_started",
                TraceEvent::ToolFinished { .. } => "tool_finished",
                TraceEvent::ToolSkipped { .. } => "tool_skipped",
                TraceEvent::ToolAborted { .. } => "tool_aborted",
                TraceEvent::ToolRejected { .. } => "tool_rejected",
                TraceEvent::HistoryRejected { .. } => "history_rejected",
            };
            let call = match record.event() {
                TraceEvent::CallRecorded { call_id }
                | TraceEvent::OutputRecorded { call_id }
                | TraceEvent::CallIdAllocated { call_id, .. }
                | TraceEvent::ToolQueued { call_id, .. }
                | TraceEvent::ToolAdmitted { call_id, .. }
                | TraceEvent::ToolStarted { call_id, .. }
                | TraceEvent::ToolFinished { call_id, .. }
                | TraceEvent::ToolSkipped { call_id }
                | TraceEvent::ToolAborted { call_id }
                | TraceEvent::ToolRejected { call_id } => Some(call_id.value()),
                _ => None,
            };
            let mut body = json!({"type":name,"thread":record.thread_id().as_str(),"session":record.session_id().as_str(),"turn":record.turn_id().value(),"step":record.step_id().map(|step|step.value()),"call":call});
            super::activity::enrich_trace(&mut body, record.event());
            if let TraceEvent::TurnStarted { task_kind } = record.event() {
                body["task_kind"] = json!(task_kind);
            }
            // TurnStarted is recorded only after the runtime has prepared this
            // turn's model. Project visible fields from that same session, never
            // a config file, provider catalog, credentials or production request.
            if matches!(record.event(), TraceEvent::TurnStarted { .. })
                && let Some(state) = turn_model
            {
                let snapshot = state.snapshot.lock().unwrap();
                body["model"] = json!({
                    "model": snapshot.model.model,
                    "name": snapshot.model.display_name,
                    "reasoning": snapshot.model.reasoning,
                });
            }
            if let TraceEvent::ContextTokensMeasured {
                tokens,
                input_capacity_tokens,
                threshold_tokens,
                source,
            } = record.event()
                && let Some(context) =
                    context_projection(*tokens, *input_capacity_tokens, *threshold_tokens, *source)
            {
                body["context"] = context;
            }
            Required(body)
        }
        RunObservation::ToolInvocation {
            turn_id,
            step_id,
            call_id,
            tool_name,
            arguments,
        } => Required(
            json!({"type":"tool_invocation","turn":turn_id.value(),"step":step_id.value(),"call":call_id.value(),"tool":tool_name,"arguments":crate::desktop_data::clip(&arguments,65536),"arguments_truncated":arguments.len()>65536}),
        ),
        RunObservation::ToolOutput {
            turn_id,
            step_id,
            call_id,
            content,
            is_error,
            approval,
        } => Required(
            json!({"type":"tool_output","turn":turn_id.value(),"step":step_id.value(),"call":call_id.value(),"content":content,"is_error":is_error,"approval":approval}),
        ),
    }
}

fn completed_with_model_preparation(
    completion: &TurnCompletion,
    turn_model: Option<&crate::turn_model::TurnModelState>,
) -> Value {
    // prepare() sets this on failed local resolution and clears it on every
    // successful preparation, before any provider request. Do not serialize
    // the diagnostic, or relabel cancellation/manual compaction/remote errors.
    let preparation_failure = matches!(
        completion,
        TurnCompletion::Regular(Err(TurnError::Model {
            kind: ModelErrorKind::LocalRejected,
            reason: None,
            facts: None,
            ..
        }))
    )
    .then(|| {
        turn_model.and_then(|state| {
            state
                .error
                .lock()
                .unwrap()
                .as_ref()
                .map(|error| match error {
                    // Export a stable category, never configuration details.
                    clew::i18n::Text::Message(message)
                        if message.key() == "config-reasoning-reselect" =>
                    {
                        "reasoning_selection_stale"
                    }
                    _ => "model_configuration_unavailable",
                })
        })
    })
    .flatten();
    let mut event = completed(completion);
    if let Some(failure) = preparation_failure {
        event["failure_kind"] = json!(failure);
    } else if let Some(kind) = event["failure_kind"].as_str()
        && (kind.starts_with("google_") || kind.starts_with("vertex_adc_"))
        && let Some(turn_model) = turn_model
    {
        // Only the actual attempted service can be reopened for repair. A
        // picker change or a different pane must not rebind this turn failure.
        let snapshot = turn_model.snapshot.lock().unwrap();
        let backend = snapshot.model.backend();
        if (kind.starts_with("google_") && backend.is_google())
            || (kind.starts_with("vertex_adc_")
                && backend == crate::app_config::ServiceBackend::GoogleVertex)
        {
            event["failure_service"] = json!(snapshot.model.service_id);
        }
    }
    event
}

fn completed(completion: &TurnCompletion) -> Value {
    match completion {
        TurnCompletion::Regular(Ok(answer)) => {
            json!({"type":"turn_result","outcome":"completed","content":answer.content(),"elapsed_ms":answer.elapsed_ms()})
        }
        TurnCompletion::Regular(Err(TurnError::Cancelled)) => {
            json!({"type":"turn_result","outcome":"cancelled"})
        }
        TurnCompletion::Regular(Err(error)) => {
            json!({"type":"turn_result","outcome":"failed","failure_kind":public_turn_failure(error)})
        }
        TurnCompletion::Compact(Ok(outcome)) => {
            json!({"type":"turn_result","outcome":"completed","task_kind":"compact","compacted":matches!(outcome, clew::CompactionOutcome::Compacted(_))})
        }
        TurnCompletion::Compact(Err(TurnError::Cancelled)) => {
            json!({"type":"turn_result","outcome":"cancelled","task_kind":"compact"})
        }
        TurnCompletion::Compact(Err(error)) => {
            json!({"type":"turn_result","outcome":"failed","task_kind":"compact","failure_kind":public_turn_failure(error)})
        }
    }
}

// Project an existing fixed class, not diagnostics, provider bytes, credentials,
// paths or a Display/Debug representation. This never changes a turn outcome.
fn public_turn_failure(error: &TurnError) -> &'static str {
    if let TurnError::Model {
        facts: Some(ModelFailureFacts::Gemini { reason, .. }),
        ..
    } = error
        && let Some(code) = crate::access_diagnostics::google_failure_code(*reason)
    {
        return code;
    }
    match error {
        TurnError::Model {
            facts: Some(ModelFailureFacts::VertexAdc(reason)),
            ..
        } => reason.code(),
        TurnError::Model {
            facts: Some(ModelFailureFacts::SiwcUsageLimitExceeded),
            ..
        } => "siwc_usage_limit",
        TurnError::Model {
            facts: Some(ModelFailureFacts::HttpStatus(413)),
            ..
        } => "model_request_too_large",
        TurnError::Model {
            facts: Some(ModelFailureFacts::SiwcServiceError),
            ..
        } => "model_service_failed",
        TurnError::Model {
            kind,
            reason: Some(reason),
            ..
        } => match reason {
            ModelErrorReason::EmptyResponse => "model_empty_response",
            ModelErrorReason::MissingTerminalEvent => "model_missing_terminal_event",
            ModelErrorReason::IncompleteToolIdentity => "model_incomplete_tool_identity",
            ModelErrorReason::MalformedToolArguments => "model_malformed_tool_arguments",
            ModelErrorReason::DuplicateToolCallId => "model_duplicate_tool_call_id",
            ModelErrorReason::ProviderResponseParse => "model_provider_response_parse",
            ModelErrorReason::OutputLimitReached => "model_output_limit_reached",
            ModelErrorReason::ContextWindowExceeded => "model_context_window_exceeded",
            ModelErrorReason::ModelRefusal => "model_refusal",
            ModelErrorReason::ProviderPaused => "model_provider_paused",
            ModelErrorReason::MalformedFunctionCall => "model_malformed_function_call",
            ModelErrorReason::HistoryProjectionInvalid => "model_history_projection_invalid",
            ModelErrorReason::ResponsesStreamRateLimit => "model_stream_rate_limited",
            ModelErrorReason::ProviderQuotaExhausted => "model_quota_exhausted",
            ModelErrorReason::ResponsesServiceFailure
                if *kind == ModelErrorKind::Authentication =>
            {
                "model_auth"
            }
            ModelErrorReason::ResponsesServiceFailure => "model_service_failed",
            ModelErrorReason::UnsupportedUserImages => "model_images_unsupported",
            ModelErrorReason::UnsupportedReasoningEffort => "model_reasoning",
        },
        TurnError::Model { kind, .. } => match kind {
            ModelErrorKind::Authentication => "model_auth",
            ModelErrorKind::RateLimited => "model_rate_limited",
            ModelErrorKind::RequestRejected => "model_rejected",
            ModelErrorKind::LocalRejected => "local_rejected",
            ModelErrorKind::Unavailable | ModelErrorKind::DeadlineExceeded => "model_unavailable",
            ModelErrorKind::InvalidResponse => "model_invalid_response",
        },
        TurnError::History(_) => "history",
        TurnError::Skills(_) => "skills",
        TurnError::ProjectInstructions(_) => "project_instructions",
        TurnError::ContextLimitExceeded { .. } | TurnError::ContextTokenLimitExceeded { .. } => {
            "context_limit"
        }
        TurnError::CompactionFailed { .. } | TurnError::IneffectiveCompaction { .. } => {
            "compaction"
        }
        TurnError::ContextLimitExceededAfterCompaction { .. }
        | TurnError::ContextTokenLimitExceededAfterCompaction { .. } => "context_limit",
        TurnError::ThreadStore(_) | TurnError::SessionUnavailableAfterPersistenceFailure => {
            "persistence"
        }
        TurnError::RepeatedToolCalls => "repeated_tool_calls",
        TurnError::Cancelled => "unknown",
    }
}

fn snapshot_item(item: clew::RestoredConversationEntry) -> Value {
    use clew::RestoredConversationEntry::*;
    match item {
        UserMessage(text) => json!({"type":"user","text":text}),
        UserMessageWithImages {
            content,
            attachments,
        } => {
            json!({"type":"user","text":content,"attachments":attachments})
        }
        AssistantMessage { content, delivered } => {
            json!({"type":"assistant","text":content,"delivered":delivered})
        }
        AssistantProcessMessage {
            session_id,
            turn_id,
            message_id,
            content,
        } => {
            json!({"type":"assistant_process","session":session_id,"turn":turn_id,"id":message_id,"text":content})
        }
        SessionBoundary(session) => json!({"type":"session","session":session}),
        TurnStarted {
            session_id,
            turn_id,
            ..
        } => json!({"type":"turn_started","session":session_id,"turn":turn_id}),
        TurnCompleted { .. } => json!({"type":"turn_completed"}),
        TurnFailed(_) => json!({"type":"turn_failed"}),
        TurnCancelled => json!({"type":"turn_cancelled"}),
        Interrupted => json!({"type":"interrupted"}),
        CompactionBoundary { .. } => json!({"type":"compaction"}),
        CollaborationMessage(_) => json!({"type":"collaboration"}),
        PeerThreadMessage(input) => json!({"type":"peer_thread_message","id":input.dispatch_id(),
            "text":input.body(),"source_thread_id":input.source_thread_id(),"source_title":input.source_title(),
            "source_workspace":input.source_workspace(),"is_result":input.is_result()}),
        CommandActivity(activity) => super::activity::command_activity(&activity),
        ToolCalls { count } => json!({"type":"tool_calls","count":count}),
        ToolOutput { is_error } => json!({"type":"tool_output","is_error":is_error}),
        ToolCall(_) => json!({"type":"tool_call"}),
        CallOutcomeUnknown => json!({"type":"unknown_call_outcome"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clew::TurnCancellation;
    use clew::approvals::{Action, ApprovalBroker, ApprovalError, Identity};

    #[test]
    fn mcp_status_response_reads_the_live_handle_and_distinguishes_missing_session() {
        use clew::mcp::{McpRuntimeStatus, McpRuntimeView};
        let state = Arc::new(Mutex::new(McpRuntimeStatus::Pending));
        let held = state.clone();
        let view: McpRuntimeView = Arc::new(move || held.lock().unwrap().clone());
        assert_eq!(mcp_runtime_status(None), Err("mcp_runtime_unavailable"));
        assert_eq!(
            mcp_runtime_status(Some(&view)).unwrap(),
            json!({"state": "pending"})
        );
        *state.lock().unwrap() = McpRuntimeStatus::Refreshing;
        assert_eq!(
            mcp_runtime_status(Some(&view)).unwrap(),
            json!({"state": "refreshing"})
        );
        *state.lock().unwrap() = McpRuntimeStatus::Partial {
            server_errors: [("example".into(), "McpCatalogBudget")].into(),
        };
        assert_eq!(
            mcp_runtime_status(Some(&view)).unwrap(),
            json!({"state":"partial","serverErrors":{"example":"McpCatalogBudget"}})
        );
        *state.lock().unwrap() = McpRuntimeStatus::Failed { code: "McpTimeout" };
        assert_eq!(
            mcp_runtime_status(Some(&view)).unwrap(),
            json!({"state": "failed", "code": "McpTimeout"})
        );
    }

    struct Endpoint {
        transport: Transport,
        control: mpsc::Receiver<Outbound>,
        prompts: mpsc::Receiver<Outbound>,
        facts: mpsc::Receiver<Outbound>,
    }

    fn endpoint() -> Endpoint {
        let (_, incoming) = mpsc::channel(1);
        let (control, replies) = mpsc::channel(1);
        let (events, facts) = mpsc::channel(1);
        let (approvals, prompts) = mpsc::channel(1);
        let (_, writer_closed) = oneshot::channel();
        Endpoint {
            transport: Transport {
                incoming,
                control,
                events,
                approvals,
                writer_closed,
                reader_state: Arc::new(AtomicU8::new(READER_OPEN)),
                write_started: Arc::new(Mutex::new(None)),
                last_id: 0,
                files: Default::default(),
                repo: None,
                thread: None,
                fork_catalog: None,
                fork_pending: Arc::default(),
                initialized: true,
                next_event: 0,
                display: None,
                peer: None,
            },
            control: replies,
            prompts,
            facts,
        }
    }

    async fn ask(
        broker: &ApprovalBroker,
    ) -> (
        u64,
        tokio::task::JoinHandle<Result<clew::approvals::Authorization, ApprovalError>>,
    ) {
        let session = broker.session("thread", "session");
        let task = tokio::spawn(async move {
            session
                .authorize(
                    Identity {
                        thread_id: "thread".into(),
                        session_id: "session".into(),
                        turn: 2,
                        step: 3,
                        call_id: 4,
                    },
                    Action::new("fixture", json!({}), None, false),
                    true,
                    &TurnCancellation::new(),
                )
                .await
        });
        let id = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(request) = broker.pending().first() {
                    break request.request_id;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        (id, task)
    }

    #[tokio::test]
    async fn close_waits_after_previously_enqueued_facts_and_requires_write_ack() {
        let Endpoint {
            transport,
            mut facts,
            ..
        } = endpoint();
        transport
            .events
            .try_send(Outbound {
                frame: Frame::Event {
                    seq: 1,
                    event: json!({"type":"input_recorded"}),
                },
                written: None,
            })
            .unwrap_or_else(|_| panic!("initial fact must fit"));
        let closed = tokio::spawn(async move { transport.close(7).await });
        assert!(matches!(
            facts.recv().await.unwrap().frame,
            Frame::Event { seq: 1, .. }
        ));
        let fence = facts.recv().await.unwrap();
        assert!(matches!(
            fence.frame,
            Frame::Response {
                id: 7,
                result: Ok(_)
            }
        ));
        assert!(!closed.is_finished());
        fence.written.unwrap().send(()).unwrap();
        assert!(closed.await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn saturated_approval_lane_explicitly_aborts_original_request() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let approval = ApprovalPort::from(broker.clone());
        let (id, waiting) = ask(&broker).await;
        let mut link = endpoint();
        link.transport
            .approvals
            .try_send(Outbound {
                frame: Frame::Approval {
                    request: json!({"fixture":"previous prompt"}),
                },
                written: None,
            })
            .unwrap_or_else(|_| panic!("fill approval lane"));
        let mut sent = BTreeMap::new();
        publish_approvals(&link.transport, Some(&approval), &mut sent).unwrap();
        assert!(sent.is_empty());
        assert!(matches!(
            link.control.recv().await.unwrap().frame,
            Frame::ApprovalFailed {request_id,reason} if request_id==id && reason=="approval_transport_overloaded"
        ));
        assert!(matches!(waiting.await.unwrap(), Err(ApprovalError::Abort)));
        assert!(broker.pending().is_empty());
    }

    #[tokio::test]
    async fn prompt_must_have_reached_pipe_and_approval_is_single_use() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let approval = ApprovalPort::from(broker.clone());
        let (id, waiting) = ask(&broker).await;
        let mut link = endpoint();
        let mut sent = BTreeMap::new();
        publish_approvals(&link.transport, Some(&approval), &mut sent).unwrap();
        assert_eq!(
            answer(Some(&approval), &mut sent, id, HumanDecision::Once),
            Err("approval_not_delivered")
        );
        assert_eq!(broker.pending().len(), 1);
        link.prompts
            .recv()
            .await
            .unwrap()
            .written
            .unwrap()
            .send(())
            .unwrap();
        assert_eq!(
            answer(Some(&approval), &mut sent, id, HumanDecision::Once).unwrap()["accepted"],
            true
        );
        assert!(waiting.await.unwrap().is_ok());
        assert_eq!(
            answer(Some(&approval), &mut sent, id, HumanDecision::Once),
            Err("unknown_approval")
        );
    }
}

#[cfg(test)]
mod context_projection_tests {
    use super::*;

    #[test]
    fn token_observation_keeps_real_over_capacity_values_and_omits_inexact_integers() {
        use ContextTokenSource::{Estimated, Hybrid};

        assert_eq!(
            context_projection(0, 100, 80, Estimated),
            Some(
                json!({"tokens":0,"input_capacity_tokens":100,"auto_compact_limit_tokens":80,"source":"estimated"})
            )
        );
        assert_eq!(
            context_projection(102, 100, 80, Hybrid).unwrap()["tokens"],
            102
        );
        assert!(context_projection(1 << 53, 100, 80, Hybrid).is_none());
        assert!(context_projection(1, 1 << 53, 80, Estimated).is_none());
        assert!(context_projection(1, 79, 80, Estimated).is_none());
        assert!(context_projection(0, 0, 0, Estimated).is_none());
    }
}

#[cfg(test)]
mod turn_failure_projection_tests {
    use super::*;

    #[test]
    fn local_preparation_failure_is_distinct_from_a_provider_rejection() {
        let config = crate::app_config::AppConfig::parse_text(
            r#"{"models":{"default_profile":"qa","services":{"qa":{"base_url":"http://127.0.0.1:9/v1","auth":{"type":"none"}}},"profiles":{"qa":{"service":"qa","model":"qa","context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}}"#,
        ).unwrap();
        let state = crate::turn_model::TurnModelState::new(
            crate::model_runtime::ModelSnapshot::prepare(config.resolve_model(Some("qa")).unwrap())
                .unwrap(),
        );
        let rejected = |kind| {
            TurnCompletion::Regular(Err(TurnError::Model {
                kind,
                reason: None,
                facts: None,
                diagnostic: "private error data".into(),
            }))
        };
        *state.error.lock().unwrap() = Some("private local configuration detail".into());
        assert_eq!(
            completed_with_model_preparation(
                &rejected(ModelErrorKind::LocalRejected),
                Some(&state)
            ),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"model_configuration_unavailable"})
        );
        assert_eq!(
            completed_with_model_preparation(
                &TurnCompletion::Regular(Err(TurnError::Cancelled)),
                Some(&state)
            )["outcome"],
            "cancelled"
        );
        *state.error.lock().unwrap() =
            Some(clew::i18n::messages::config_reasoning_reselect("qa").into());
        assert_eq!(
            completed_with_model_preparation(
                &rejected(ModelErrorKind::LocalRejected),
                Some(&state)
            ),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"reasoning_selection_stale"})
        );
        // Even if a preparation diagnostic is present, a provider rejection
        // must not be relabeled as a local preparation failure.
        assert_eq!(
            completed_with_model_preparation(
                &rejected(ModelErrorKind::RequestRejected),
                Some(&state)
            )["failure_kind"],
            "model_rejected"
        );
        // Successful preparation clears the previous failure before HTTP.
        *state.error.lock().unwrap() = None;
        assert_eq!(
            completed_with_model_preparation(
                &rejected(ModelErrorKind::LocalRejected),
                Some(&state)
            )["failure_kind"],
            "local_rejected"
        );
        assert_eq!(
            completed_with_model_preparation(
                &rejected(ModelErrorKind::RequestRejected),
                Some(&state)
            )["failure_kind"],
            "model_rejected"
        );
        assert_eq!(
            completed_with_model_preparation(&rejected(ModelErrorKind::RequestRejected), None)["failure_kind"],
            "model_rejected"
        );
    }

    #[test]
    fn gemini_terminal_failure_names_only_the_frozen_service_for_repair() {
        struct FixtureKey;
        impl crate::credentials::CredentialStore for FixtureKey {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Ok(Some("synthetic-key".into()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let config = crate::app_config::AppConfig::parse_text(
            r#"{"models":{"services":{"google-fixture":{"backend":"gemini_developer","auth":{"type":"local_credential","reference":"test-ref"}}},"profiles":{"p":{"service":"google-fixture","model":"fixture-text","protocol":"gemini_generate_content","reasoning":{"mode":"service_default"},"context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}}"#,
        ).unwrap();
        let state = crate::turn_model::TurnModelState::new(
            crate::model_runtime::ModelSnapshot::prepare_with_credentials(
                config.resolve_model(Some("p")).unwrap(),
                &FixtureKey,
            )
            .unwrap(),
        );
        let failure = TurnCompletion::Regular(Err(TurnError::Model {
            kind: ModelErrorKind::RequestRejected,
            reason: None,
            facts: Some(ModelFailureFacts::Gemini {
                status: Some(403),
                reason: clew::GeminiFailureReason::ApiDisabled,
            }),
            diagnostic: "private response with synthetic-key".into(),
        }));
        assert_eq!(
            completed_with_model_preparation(&failure, Some(&state)),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"google_api_disabled",
                "failure_service":"google-fixture"}),
        );
        assert_eq!(
            completed_with_model_preparation(&failure, None),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"google_api_disabled"}),
        );

        let adc_failure = TurnCompletion::Regular(Err(TurnError::Model {
            kind: ModelErrorKind::Authentication,
            reason: None,
            facts: Some(ModelFailureFacts::VertexAdc(
                clew::VertexAdcError::SourceUnavailable,
            )),
            diagnostic: "private SDK credential details".into(),
        }));
        assert_eq!(
            completed_with_model_preparation(&adc_failure, Some(&state)),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"vertex_adc_source_unavailable"}),
        );
        // Terminal feedback uses the frozen identity only, not a live
        // credential read. This synthetic identity deliberately has no ADC.
        let vertex = crate::app_config::AppConfig::parse_text(
            r#"{"models":{"services":{"vertex-fixture":{"backend":"google_vertex","auth":{"type":"google_adc"},"vertex":{"project":"fixture-project","location":"global"}}},"profiles":{"p":{"service":"vertex-fixture","model":"fixture-text","protocol":"gemini_generate_content","reasoning":{"mode":"service_default"},"context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":49152}}}}"#,
        ).unwrap();
        state.snapshot.lock().unwrap().model = vertex.resolve_model(Some("p")).unwrap();
        assert_eq!(
            completed_with_model_preparation(&adc_failure, Some(&state)),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"vertex_adc_source_unavailable",
                   "failure_service":"vertex-fixture"}),
        );
    }

    #[test]
    fn terminal_failure_preserves_model_reasons_without_provider_text() {
        use ModelErrorReason::*;
        for (kind, reason, expected) in [
            (
                ModelErrorKind::InvalidResponse,
                Some(EmptyResponse),
                "model_empty_response",
            ),
            (
                ModelErrorKind::InvalidResponse,
                Some(MissingTerminalEvent),
                "model_missing_terminal_event",
            ),
            (
                ModelErrorKind::InvalidResponse,
                Some(IncompleteToolIdentity),
                "model_incomplete_tool_identity",
            ),
            (
                ModelErrorKind::InvalidResponse,
                Some(MalformedToolArguments),
                "model_malformed_tool_arguments",
            ),
            (
                ModelErrorKind::InvalidResponse,
                Some(DuplicateToolCallId),
                "model_duplicate_tool_call_id",
            ),
            (
                ModelErrorKind::InvalidResponse,
                Some(ProviderResponseParse),
                "model_provider_response_parse",
            ),
            (
                ModelErrorKind::RequestRejected,
                Some(OutputLimitReached),
                "model_output_limit_reached",
            ),
            (
                ModelErrorKind::RequestRejected,
                Some(ContextWindowExceeded),
                "model_context_window_exceeded",
            ),
            (
                ModelErrorKind::RequestRejected,
                Some(ModelRefusal),
                "model_refusal",
            ),
            (
                ModelErrorKind::RequestRejected,
                Some(ProviderPaused),
                "model_provider_paused",
            ),
            (
                ModelErrorKind::RequestRejected,
                Some(MalformedFunctionCall),
                "model_malformed_function_call",
            ),
            (
                ModelErrorKind::InvalidResponse,
                None,
                "model_invalid_response",
            ),
            (
                ModelErrorKind::RequestRejected,
                Some(HistoryProjectionInvalid),
                "model_history_projection_invalid",
            ),
            (
                ModelErrorKind::RateLimited,
                Some(ResponsesStreamRateLimit),
                "model_stream_rate_limited",
            ),
            (
                ModelErrorKind::RequestRejected,
                Some(ProviderQuotaExhausted),
                "model_quota_exhausted",
            ),
            (
                ModelErrorKind::Unavailable,
                Some(ResponsesServiceFailure),
                "model_service_failed",
            ),
            (
                ModelErrorKind::Authentication,
                Some(ResponsesServiceFailure),
                "model_auth",
            ),
        ] {
            let error = TurnError::Model {
                kind,
                reason,
                diagnostic: "Authorization: Bearer secret prompt".into(),
                facts: None,
            };
            assert_eq!(
                completed(&TurnCompletion::Regular(Err(error))),
                json!({"type":"turn_result","outcome":"failed","failure_kind":expected})
            );
        }
        assert_eq!(
            public_turn_failure(&TurnError::Model {
                kind: ModelErrorKind::Unavailable,
                reason: None,
                diagnostic: "private".into(),
                facts: Some(ModelFailureFacts::SiwcServiceError),
            }),
            "model_service_failed"
        );
    }

    #[test]
    fn terminal_failure_projects_only_the_existing_public_class() {
        assert_eq!(
            completed(&TurnCompletion::Regular(Err(
                TurnError::ProjectInstructions(clew::project_instructions::InstructionLoadError {
                    path: "/fixture/not-for-the-client/AGENTS.md".into(),
                    cause: clew::RepositoryError::AccessDenied,
                })
            ))),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"project_instructions"})
        );
        let event = completed(&TurnCompletion::Regular(Err(TurnError::Model {
            kind: ModelErrorKind::Authentication,
            reason: None,
            diagnostic: "Bearer private provider response and path".into(),
            facts: None,
        })));
        assert_eq!(
            event,
            json!({"type":"turn_result","outcome":"failed","failure_kind":"model_auth"})
        );
        assert_eq!(
            completed(&TurnCompletion::Regular(Err(TurnError::Model {
                kind: ModelErrorKind::RequestRejected,
                reason: None,
                diagnostic: "synthetic private provider diagnostic".into(),
                facts: Some(ModelFailureFacts::SiwcUsageLimitExceeded),
            }))),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"siwc_usage_limit"})
        );
        assert_eq!(
            completed(&TurnCompletion::Regular(Err(TurnError::Model {
                kind: ModelErrorKind::RequestRejected,
                reason: None,
                diagnostic: "provider text is not a user-facing error".into(),
                facts: Some(ModelFailureFacts::HttpStatus(413)),
            }))),
            json!({"type":"turn_result","outcome":"failed","failure_kind":"model_request_too_large"})
        );
        assert_eq!(
            completed(&TurnCompletion::Regular(Err(
                TurnError::SessionUnavailableAfterPersistenceFailure
            )))["failure_kind"],
            "persistence"
        );
        assert_eq!(
            completed(&TurnCompletion::Regular(Err(TurnError::Cancelled))),
            json!({"type":"turn_result","outcome":"cancelled"})
        );
    }
}

#[cfg(test)]
mod desktop_skill_policy_tests {
    use super::*;
    use clew::skills::{SkillLimits, SkillRoot, SkillSource};
    #[tokio::test]
    async fn exact_policy_marks_boundary_and_explicit_refresh_adopts_without_model() {
        let root = std::env::temp_dir().join(format!(
            "clew-desktop-skill-policy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for dir in ["one", "two"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(
                root.join(dir).join("SKILL.md"),
                "---\nname: shared-name\ndescription: fixture\n---\nFixture method",
            )
            .unwrap();
        }
        let session = SkillsSession::new(
            vec![SkillRoot {
                path: root.clone(),
                source: SkillSource::Extra,
            }],
            vec![],
            SkillLimits::default(),
        )
        .unwrap();
        let runtime = ToolExecutionRuntime::new(1);
        assert_eq!(
            refresh_skills(Some(session.clone()), &runtime)
                .await
                .unwrap()["status"],
            "refreshed"
        );
        let catalog = session.catalog().unwrap();
        let chosen = SkillSelection::from_entry(&catalog.entries()[0]);
        assert_eq!(
            set_skill_policy(Some(&session), &chosen.reference_id(), false).unwrap()["status"],
            "queued"
        );
        assert!(session.needs_refresh());
        assert_eq!(
            set_skill_policy(Some(&session), &"0".repeat(64), true).unwrap_err(),
            "skill_selection_unavailable"
        );
        refresh_skills(Some(session.clone()), &runtime)
            .await
            .unwrap();
        let catalog = session.catalog().unwrap();
        assert_eq!(catalog.entries().iter().filter(|e| e.enabled).count(), 1);
        assert!(
            !catalog
                .entries()
                .iter()
                .find(|e| e.package.id().path() == chosen.id)
                .unwrap()
                .enabled
        );
        assert_eq!(
            refresh_skills(None, &runtime).await.unwrap_err(),
            "skill_catalog_unavailable"
        );
        drop(session);
        std::fs::remove_dir_all(root).unwrap();
    }
}
