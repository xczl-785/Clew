#![cfg(unix)]
use super::*;
use clew::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, NoTools, ProviderCallId,
    SessionIdentity, ToolAuthorizationFuture, ToolCallContext, ToolCallIntent, ToolExecutor,
    ToolJob, ToolResult, TurnCancellation,
    approvals::{Action, ApprovalBroker, ApprovalMode, ApprovalSession, Identity},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io,
    os::unix::net::UnixStream,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{io::BufReader, net::UnixStream as AsyncSocket, sync::mpsc};
use wire::{Command, Frame, Request, VERSION};

struct ModelFixture(VecDeque<ModelResponse>);
impl Model for ModelFixture {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        Ok(self.0.pop_front().expect("fixture response"))
    }
}

struct Peer {
    write: tokio::net::unix::OwnedWriteHalf,
    response: mpsc::UnboundedReceiver<(u64, Result<Value, String>)>,
    present: mpsc::UnboundedReceiver<Frame>,
    read: tokio::task::JoinHandle<()>,
    sent: u64,
}

impl Peer {
    fn pair() -> (server::Transport, Self) {
        let (host, peer) = UnixStream::pair().unwrap();
        let transport =
            server::Transport::attach(io::BufReader::new(host.try_clone().unwrap()), host).unwrap();
        peer.set_nonblocking(true).unwrap();
        let (read, write) = AsyncSocket::from_std(peer).unwrap().into_split();
        let (send_response, response) = mpsc::unbounded_channel();
        let (send_event, present) = mpsc::unbounded_channel();
        let read = tokio::spawn(async move {
            let mut reader = BufReader::new(read);
            while let Ok(Some(frame)) = wire::read_frame(&mut reader).await {
                match frame {
                    Frame::Response { id, result } => {
                        let _ = send_response.send((id, result));
                    }
                    event => {
                        let _ = send_event.send(event);
                    }
                }
            }
        });
        (
            transport,
            Self {
                write,
                response,
                present,
                read,
                sent: 0,
            },
        )
    }

    async fn ask(&mut self, command: Command) -> Result<Value, String> {
        self.sent += 1;
        wire::write_frame(
            &mut self.write,
            &Request {
                id: self.sent,
                command,
            },
        )
        .await
        .unwrap();
        let (id, reply) = time(self.response.recv()).await.unwrap();
        assert_eq!(id, self.sent);
        reply
    }

    async fn next(&mut self) -> Frame {
        time(self.present.recv()).await.unwrap()
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.read.abort();
    }
}

async fn time<F: std::future::Future>(test: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(5), test)
        .await
        .expect("bounded transport test")
}

#[tokio::test]
async fn pipe_responses_progress_with_presentation_paused_then_committed_facts_drain_in_order() {
    let (transport, mut client) = Peer::pair();
    let agent = Agent::new(
        ModelFixture(
            (0..4)
                .map(|i| ModelResponse::final_text(format!("reply-{i}")))
                .collect(),
        ),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let host = tokio::spawn(server::serve(
        transport,
        Some(SessionPort::<_, NoTools, _>::new(agent)),
        || async { Err("unexpected") },
    ));
    client
        .ask(Command::Hello { version: VERSION })
        .await
        .unwrap();
    client
        .ask(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "input".into(),
            text: "first question".into(),
        })
        .await
        .unwrap();
    // Wait for a backlog in the presentation queue but do not dequeue any of it.
    time(async {
        while client.present.len() < 4 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    client.ask(Command::Ping).await.unwrap();
    assert!(client.present.len() >= 4);
    let mut reliable = Vec::new();
    loop {
        if let Frame::Event { seq, event } = client.next().await {
            if seq > 0 {
                reliable.push((seq, event["type"].as_str().unwrap().to_owned()));
            }
            if event["type"] == "turn_result" {
                break;
            }
        }
    }
    assert_eq!(
        reliable.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(),
        (1..=reliable.len() as u64).collect::<Vec<_>>()
    );
    let loc = |kind: &str| {
        reliable
            .iter()
            .position(|(_, current)| current == kind)
            .unwrap()
    };
    assert!(loc("input_recorded") < loc("assistant_committed"));
    assert!(loc("assistant_committed") < loc("turn_completed"));
    assert!(loc("turn_completed") < loc("turn_result"));
    client.ask(Command::Close).await.unwrap();
    time(host).await.unwrap().unwrap();
}

struct CounterTool {
    session: ApprovalSession,
    starts: Arc<AtomicUsize>,
    oversized: bool,
}
impl ToolExecutor for CounterTool {
    fn approval_session(&self) -> Option<&ApprovalSession> {
        Some(&self.session)
    }
    fn prepare_authorization(
        &mut self,
        name: &str,
        args: &str,
        ctx: &ToolCallContext<'_>,
        cancellation: TurnCancellation,
    ) -> Option<ToolAuthorizationFuture> {
        let session = self.session.clone();
        let identity = Identity {
            thread_id: ctx.identity.thread_id().as_str().into(),
            session_id: ctx.identity.session_id().as_str().into(),
            turn: ctx.turn_id.value(),
            step: ctx.step_id.value(),
            call_id: ctx.call_id.value(),
        };
        let args = if self.oversized {
            json!({"test_payload":"x".repeat(530*1024)})
        } else {
            serde_json::from_str(args).unwrap()
        };
        let action = Action::new(name, args, None, false);
        Some(Box::pin(async move {
            session
                .authorize(identity, action, true, &cancellation)
                .await
        }))
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        let starts = self.starts.clone();
        Box::new(move |_| {
            starts.fetch_add(1, Ordering::SeqCst);
            ToolResult::success("fixture")
        })
    }
}
fn approval_agent(
    broker: &ApprovalBroker,
    starts: Arc<AtomicUsize>,
    oversized: bool,
) -> Agent<ModelFixture, CounterTool> {
    let model = ModelFixture(
        [
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("synthetic"),
                "counter",
                "{}",
            )),
            ModelResponse::final_text("concluded"),
        ]
        .into_iter()
        .collect(),
    );
    Agent::with_tool_executor(
        model,
        CounterTool {
            session: broker.session("thread", "session"),
            starts,
            oversized,
        },
        AgentLimits::new(2, 2_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
}

#[tokio::test]
async fn eof_during_real_pending_ask_closes_broker_and_does_not_start_worker() {
    let (transport, mut client) = Peer::pair();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let starts = Arc::new(AtomicUsize::new(0));
    let port = SessionPort::new(approval_agent(&broker, starts.clone(), false));
    let host = tokio::spawn(server::serve(transport, Some(port), || async {
        Err("unexpected")
    }));
    client
        .ask(Command::Hello { version: VERSION })
        .await
        .unwrap();
    client
        .ask(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "input".into(),
            text: "ask first".into(),
        })
        .await
        .unwrap();
    let request = loop {
        if let Frame::Approval { request } = client.next().await {
            break request;
        }
    };
    assert_eq!(request["thread_id"], "thread");
    assert_eq!(request["session_id"], "session");
    let id = request["request_id"].as_u64().unwrap();
    assert!(
        client
            .ask(Command::Approval {
                request_id: id + 1,
                decision: wire::HumanDecision::Once
            })
            .await
            .is_err()
    );
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    client.ask(Command::Ping).await.unwrap();
    uh_shutdown(&mut client).await;
    time(host).await.unwrap().unwrap();
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    assert!(broker.pending().is_empty());
    assert!(
        broker
            .respond(id, clew::approvals::Decision::Approved)
            .is_err()
    );
}
async fn uh_shutdown(client: &mut Peer) {
    use tokio::io::AsyncWriteExt;
    client.write.shutdown().await.unwrap();
}

#[tokio::test]
async fn oversized_approval_is_not_silently_approved_and_does_not_strand_turn() {
    let (transport, mut client) = Peer::pair();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let starts = Arc::new(AtomicUsize::new(0));
    let port = SessionPort::new(approval_agent(&broker, starts.clone(), true));
    let host = tokio::spawn(server::serve(transport, Some(port), || async {
        Err("unexpected")
    }));
    client
        .ask(Command::Hello { version: VERSION })
        .await
        .unwrap();
    client
        .ask(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "input".into(),
            text: "ask first".into(),
        })
        .await
        .unwrap();
    let mut rejected = false;
    loop {
        match client.next().await {
            Frame::ApprovalFailed { reason, .. } => {
                assert_eq!(reason, "approval_details_too_large");
                rejected = true;
            }
            Frame::Approval { .. } => panic!("oversized request must not be accepted"),
            Frame::Event { event, .. } if event["type"] == "turn_result" => break,
            _ => {}
        }
    }
    assert!(rejected);
    client.ask(Command::Close).await.unwrap();
    time(host).await.unwrap().unwrap();
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn only_valid_live_web_request_reaches_stdio_approval() {
    use clew::permissions::{NetworkPermission, PermissionSettings};
    use clew::web::{PageInput, SearchResult, WebError, WebRetrieval};
    use clew::{RepositoryBinding, ToolRegistry};

    #[derive(Default)]
    struct FixtureWeb(AtomicUsize);
    impl WebRetrieval for FixtureWeb {
        fn search(&self, query: &str, _: &TurnCancellation) -> Result<SearchResult, WebError> {
            assert_eq!(query, "public documentation");
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(SearchResult {
                sources: vec![],
                warnings: vec![],
            })
        }
        fn fetch(&self, _: &str, _: &TurnCancellation) -> Result<PageInput, WebError> {
            panic!("invalid or cache-only web_open must not fetch")
        }
    }

    let root = tempfile::tempdir().unwrap();
    let repository = RepositoryBinding::new(root.path()).unwrap();
    let permissions = PermissionSettings {
        network: NetworkPermission::Deny,
        ..Default::default()
    }
    .resolve(repository.root(), &[])
    .unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let web = Arc::new(FixtureWeb::default());
    let tools = ToolRegistry::new(repository)
        .with_permissions(permissions)
        .unwrap()
        .with_web_retrieval("wire-web", web.clone())
        .with_approvals(broker.session("thread", "session"));
    let call = |name, args: Value| {
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("synthetic"),
            name,
            args.to_string(),
        ))
    };
    let agent = Agent::with_tool_executor(
        ModelFixture(VecDeque::from([
            call(
                "web_open",
                json!({"url":"https://example.test/docs","doc_ref":"not-a-url"}),
            ),
            call("web_search", json!({"query":" \t "})),
            call(
                "web_open",
                json!({"doc_ref":"earlier","sandbox_permissions":"use_additional","additional_permissions":{"network":true}}),
            ),
            call("web_search", json!({"query":"public documentation"})),
            ModelResponse::final_text("done"),
        ])),
        tools,
        AgentLimits::new(6, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let (transport, mut client) = Peer::pair();
    let host = tokio::spawn(server::serve(
        transport,
        Some(SessionPort::new(agent)),
        || async { Err("unexpected") },
    ));
    client
        .ask(Command::Hello { version: VERSION })
        .await
        .unwrap();
    client
        .ask(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "input".into(),
            text: "Check public documentation".into(),
        })
        .await
        .unwrap();
    let mut approvals = 0;
    let mut results = Vec::new();
    loop {
        match client.next().await {
            Frame::Approval { request } => {
                assert_eq!(request["tool"], "web_search");
                assert_eq!(request["arguments"]["query"], "public documentation");
                assert_eq!(request["scope"]["network"], true);
                assert_eq!(web.0.load(Ordering::SeqCst), 0);
                approvals += 1;
                client
                    .ask(Command::Approval {
                        request_id: request["request_id"].as_u64().unwrap(),
                        decision: wire::HumanDecision::Once,
                    })
                    .await
                    .unwrap();
            }
            Frame::Event { event, .. } if event["type"] == "tool_output" => {
                let body: Value = serde_json::from_str(event["content"].as_str().unwrap()).unwrap();
                results.push(body["error"]["code"].as_str().map(str::to_owned));
            }
            Frame::Event { event, .. } if event["type"] == "turn_result" => {
                assert_eq!(event["outcome"], "completed");
                break;
            }
            _ => {}
        }
    }
    assert_eq!(approvals, 1);
    assert_eq!(
        results,
        [
            Some("InvalidArguments".into()),
            Some("InvalidArguments".into()),
            Some("ApprovalRejected".into()),
            None,
        ]
    );
    assert_eq!(web.0.load(Ordering::SeqCst), 1);
    client.ask(Command::Close).await.unwrap();
    time(host).await.unwrap().unwrap();
    assert!(broker.pending().is_empty());
}

struct RawPipes {
    requests: AsyncSocket,
    output: BufReader<AsyncSocket>,
    next_id: u64,
}

impl RawPipes {
    fn pair<W: io::Write + Send + 'static>(
        window: usize,
        wrap: impl FnOnce(UnixStream) -> W,
    ) -> (server::Transport, Self) {
        // Independent kernel sockets model independent stdin and stdout. In
        // particular closing the stdout reader leaves stdin open for this test.
        let (requests, server_in) = UnixStream::pair().unwrap();
        let (server_out, output) = UnixStream::pair().unwrap();
        let transport = server::Transport::attach_with_event_window(
            io::BufReader::new(server_in),
            wrap(server_out),
            window,
        )
        .unwrap();
        requests.set_nonblocking(true).unwrap();
        output.set_nonblocking(true).unwrap();
        (
            transport,
            Self {
                requests: AsyncSocket::from_std(requests).unwrap(),
                output: BufReader::new(AsyncSocket::from_std(output).unwrap()),
                next_id: 0,
            },
        )
    }

    async fn command(&mut self, command: Command) -> u64 {
        self.next_id += 1;
        wire::write_frame(
            &mut self.requests,
            &Request {
                id: self.next_id,
                command,
            },
        )
        .await
        .unwrap();
        self.next_id
    }

    async fn next(&mut self) -> Frame {
        time(wire::read_frame(&mut self.output))
            .await
            .unwrap()
            .unwrap()
    }

    async fn response(&mut self, id: u64) {
        loop {
            if let Frame::Response {
                id: received,
                result,
            } = self.next().await
            {
                assert_eq!(id, received);
                result.unwrap();
                break;
            }
        }
    }
}

struct FirstFactGate {
    output: UnixStream,
    entered: Option<tokio::sync::oneshot::Sender<()>>,
    release: std::sync::mpsc::Receiver<()>,
}
impl io::Write for FirstFactGate {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes
            .windows(b"\"type\":\"turn_started\"".len())
            .any(|part| part == b"\"type\":\"turn_started\"")
            && let Some(entered) = self.entered.take()
        {
            let _ = entered.send(());
            self.release
                .recv_timeout(Duration::from_secs(4))
                .map_err(io::Error::other)?;
        }
        self.output.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

struct HeldReply {
    permit: Option<tokio::sync::oneshot::Receiver<()>>,
    resumed: Option<tokio::sync::oneshot::Sender<()>>,
}
impl Model for HeldReply {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.permit.take().unwrap().await.unwrap();
        self.resumed.take().unwrap().send(()).unwrap();
        Ok(ModelResponse::final_text("released"))
    }
}

#[tokio::test]
async fn normal_fact_enqueued_and_not_written_does_not_pin_turn_polling() {
    let (entered, gate) = tokio::sync::oneshot::channel();
    let (release, block) = std::sync::mpsc::channel();
    let (resume_reply, permit) = tokio::sync::oneshot::channel();
    let (resumed, proof) = tokio::sync::oneshot::channel();
    let (transport, mut peer) = RawPipes::pair(24, |output| FirstFactGate {
        output,
        entered: Some(entered),
        release: block,
    });
    let agent = Agent::new(
        HeldReply {
            permit: Some(permit),
            resumed: Some(resumed),
        },
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("fixture-thread", "fixture-session").unwrap(),
    );
    let host = tokio::spawn(server::serve(
        transport,
        Some(SessionPort::new(agent)),
        || async { Err("unexpected") },
    ));
    // Send Start but don't require its response to precede turn_started on the pipe.
    let hi = peer.command(Command::Hello { version: VERSION }).await;
    peer.response(hi).await;
    let start = peer
        .command(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "fixture-input".into(),
            text: "fixture-question".into(),
        })
        .await;
    time(gate).await.unwrap();
    resume_reply.send(()).unwrap();
    // The physical writer is still held while the previously suspended model is polled again.
    tokio::time::timeout(Duration::from_secs(2), proof)
        .await
        .expect("turn waited for a physical write despite spare capacity")
        .unwrap();
    release.send(()).unwrap();
    peer.response(start).await;
    let close = peer.command(Command::Close).await;
    peer.response(close).await;
    time(host).await.unwrap().unwrap();
}

struct LargeWrite {
    output: UnixStream,
    entered: Option<tokio::sync::oneshot::Sender<()>>,
    written: Arc<AtomicUsize>,
    // Graceful Close fences an already-produced terminal fact rather than
    // assuming a full queue proves that a turn has finished.
    terminal_release: Option<std::sync::mpsc::Receiver<()>>,
}
impl io::Write for LargeWrite {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let selected = if self.terminal_release.is_some() {
            bytes
                .windows(b"\"type\":\"turn_result\"".len())
                .any(|part| part == b"\"type\":\"turn_result\"")
        } else {
            bytes.len() >= 512 * 1024
        };
        if !selected || self.entered.is_none() {
            return self.output.write(bytes);
        }
        let _ = self.entered.take().unwrap().send(());
        if let Some(release) = &self.terminal_release {
            release
                .recv_timeout(Duration::from_secs(4))
                .map_err(io::Error::other)?;
        }
        self.output.write_all(bytes)?;
        self.written.store(1, Ordering::Release);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

struct DurableFixture(std::path::PathBuf);
impl DurableFixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(crate::new_runtime_id("stdio-backpressure"));
        std::fs::create_dir_all(path.join("repo")).unwrap();
        Self(path)
    }
    fn log(&self) -> std::path::PathBuf {
        self.0.join("history.jsonl")
    }
}
impl Drop for DurableFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy)]
enum SaturationEnd {
    Drain,
    BrokenOutput,
    GracefulClose,
}

async fn physical_saturation(end: SaturationEnd) {
    let (entered, large_write) = tokio::sync::oneshot::channel();
    let graceful = matches!(end, SaturationEnd::GracefulClose);
    let (release, block) = std::sync::mpsc::channel();
    let written = Arc::new(AtomicUsize::new(0));
    let observed = written.clone();
    let (transport, mut peer) = RawPipes::pair(1, |output| LargeWrite {
        output,
        entered: Some(entered),
        written,
        terminal_release: graceful.then_some(block),
    });
    let free_slots = transport.facts_probe();
    let fixture = DurableFixture::new();
    let repo = clew::RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let store = clew::JsonlThreadStore::create(fixture.log(), "fixture-thread", &repo).unwrap();
    // For Drain/BrokenOutput use the original OS saturation. For Close,
    // preceding frames must fit the pipe so the writer can reach the actual
    // terminal fact, then wait at that precise physical write.
    let body = if graceful {
        "committed terminal answer".to_owned()
    } else {
        "x".repeat(2 * 1024 * 1024)
    };
    let agent = Agent::new(
        ModelFixture([ModelResponse::final_text(body.clone())].into()),
        AgentLimits::new(1, 8_000_000).unwrap(),
        SessionIdentity::new("fixture-thread", "fixture-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let host = tokio::spawn(server::serve(
        transport,
        Some(SessionPort::new(agent)),
        || async { Err("unexpected") },
    ));

    let hello = peer.command(Command::Hello { version: VERSION }).await;
    peer.response(hello).await;
    let start = peer
        .command(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "fixture-input".into(),
            text: "fixture-question".into(),
        })
        .await;
    // The writer is now physically held on the selected frame. Drain and
    // disconnect retain actual OS saturation: their 2 MiB frame cannot fit.
    // Close instead has proof that turn_result is already produced, not merely
    // that the pipeline is full while the Turn might still be running.
    time(large_write).await.unwrap();
    if !graceful {
        time(async {
            while free_slots() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await;
    }
    assert_eq!(
        observed.load(Ordering::Acquire),
        0,
        "writer unexpectedly finished while peer was physically paused"
    );

    if matches!(end, SaturationEnd::BrokenOutput) {
        drop(peer.output);
        let error = time(host).await.unwrap().unwrap_err();
        assert!(error.to_string().contains("writer_closed"), "{error:?}");
        return;
    }
    let ping = peer.command(Command::Ping).await;
    let close_inside_pressure = if graceful {
        let close = peer.command(Command::Close).await;
        tokio::time::timeout(Duration::from_secs(2), async {
            // The ACK must queue behind the held terminal write on the
            // one-slot fact lane, not use the independent control lane.
            while free_slots() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("Close acknowledgement must queue behind the terminal fact");
        assert_eq!(observed.load(Ordering::Acquire), 0);
        assert!(
            !host.is_finished(),
            "Close succeeded before the terminal write"
        );
        release.send(()).unwrap();
        Some(close)
    } else {
        None
    };
    let mut saw_close = close_inside_pressure.is_none();
    let mut seen_start = false;
    let mut seen_ping = false;
    let mut seen_terminal = false;
    let mut facts = Vec::new();
    while !seen_start || !seen_ping || !seen_terminal || !saw_close {
        let frame = peer.next().await;
        match frame {
            Frame::Response { id, result } if id == start => {
                seen_start = true;
                result.unwrap();
            }
            Frame::Response { id, result } if id == ping => {
                seen_ping = true;
                result.unwrap();
            }
            Frame::Response { id, result } if Some(id) == close_inside_pressure => {
                assert!(
                    seen_terminal,
                    "close bypassed already-produced terminal facts"
                );
                assert_eq!(result.unwrap()["closed"], true);
                saw_close = true;
            }
            Frame::Event { seq, event } if seq != 0 => {
                seen_terminal |= event["type"] == "turn_result";
                facts.push((seq, event));
            }
            _ => {}
        }
    }
    assert_eq!(observed.load(Ordering::Acquire), 1);
    assert_eq!(
        facts.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        (1..=facts.len() as u64).collect::<Vec<_>>()
    );
    let names = facts
        .iter()
        .map(|(_, event)| event["type"].as_str().unwrap())
        .collect::<Vec<_>>();
    let unique = |name| {
        assert_eq!(names.iter().filter(|value| **value == name).count(), 1);
        names.iter().position(|value| *value == name).unwrap()
    };
    assert!(unique("input_recorded") < unique("assistant_committed"));
    assert!(unique("assistant_committed") < unique("turn_completed"));
    assert!(unique("turn_completed") < unique("turn_result"));
    if close_inside_pressure.is_none() {
        let close = peer.command(Command::Close).await;
        peer.response(close).await;
    }
    time(host).await.unwrap().unwrap();
    let log = clew::JsonlThreadStore::open(fixture.log()).unwrap();
    assert!(
        log.restored_history().entries().iter().any(
            |entry| matches!(entry, clew::HistoryEntry::AssistantMessage(text) if text==&body)
        )
    );
}

#[tokio::test]
async fn physical_stdout_saturation_then_recovery_preserves_committed_sequence() {
    physical_saturation(SaturationEnd::Drain).await;
}

#[tokio::test]
async fn physical_stdout_disconnect_reports_failure_instead_of_hanging() {
    physical_saturation(SaturationEnd::BrokenOutput).await;
}

#[tokio::test]
async fn saturated_close_delivers_preexisting_facts_before_success() {
    physical_saturation(SaturationEnd::GracefulClose).await;
}

#[path = "activity_tests.rs"]
mod activity_tests;

#[tokio::test]
async fn start_images_checks_fresh_turn_capability_not_connection_snapshot() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use clew::{JsonlThreadStore, NoCompactor, PreparedTurn, RepositoryBinding};
    struct ImagesModel {
        supported: bool,
        samples: Arc<AtomicUsize>,
    }
    impl Model for ImagesModel {
        fn supports_user_images(&self) -> bool {
            self.supported
        }
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            assert!(self.supported && !request.history().is_empty());
            self.samples.fetch_add(1, Ordering::SeqCst);
            Ok(ModelResponse::final_text("synthetic image received"))
        }
    }
    struct Lifecycle {
        port: Option<SessionPort<ImagesModel, NoTools, NoCompactor>>,
        prepared: Arc<AtomicUsize>,
    }
    impl server::SessionLifecycle<ImagesModel, NoTools, NoCompactor> for Lifecycle {
        fn working_model(&self) -> Option<Value> {
            Some(json!({"userImagesPending":true}))
        }
        async fn prepare(
            &mut self,
        ) -> Result<SessionPort<ImagesModel, NoTools, NoCompactor>, &'static str> {
            self.prepared.fetch_add(1, Ordering::SeqCst);
            Ok(self.port.take().unwrap())
        }
    }
    let mut png = vec![];
    {
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[200, 20, 10])
            .unwrap();
    }
    let image = format!("data:image/png;base64,{}", STANDARD.encode(png));
    for (ready, turn_ready) in [(false, false), (false, true), (true, false), (true, true)] {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("repo")).unwrap();
        let samples = Arc::new(AtomicUsize::new(0));
        let prepared = Arc::new(AtomicUsize::new(0));
        let store = JsonlThreadStore::create(
            root.path().join("thread.jsonl"),
            "image-fixture",
            &RepositoryBinding::new(root.path().join("repo")).unwrap(),
        )
        .unwrap();
        let calls = samples.clone();
        let agent = Agent::new(
            ImagesModel {
                supported: ready,
                samples: samples.clone(),
            },
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("image-fixture", "session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap()
        .with_turn_preparation(move |_| {
            Ok(Some(PreparedTurn {
                notice: None,
                model: ImagesModel {
                    supported: turn_ready,
                    samples: calls.clone(),
                },
                compactor: NoCompactor,
                limits: AgentLimits::new(1, 1_000_000).unwrap(),
                model_request_timing: None,
                usage_model_identity: None,
            }))
        });
        let (transport, mut client) = Peer::pair();
        let host = tokio::spawn(server::serve_with_lifecycle(
            transport,
            None,
            Lifecycle {
                port: Some(SessionPort::new(agent)),
                prepared: prepared.clone(),
            },
        ));
        client
            .ask(Command::Hello { version: VERSION })
            .await
            .unwrap();
        let reply = client
            .ask(Command::StartImages {
                input_id: "image-input".into(),
                text: "fixture".into(),
                skills: vec![],
                desktop_user: true,
                images: vec![wire::WireUserImage(image.clone())],
            })
            .await;
        assert_eq!(
            prepared.load(Ordering::SeqCst),
            1,
            "Start uses the normal lazy connection preparation"
        );
        assert_eq!(reply.unwrap()["accepted"], true);
        loop {
            if let Frame::Event { event, .. } = client.next().await {
                if event["type"] == "turn_result" {
                    if !turn_ready {
                        assert_eq!(event["failure_kind"], "model_images_unsupported");
                    } else {
                        assert_eq!(event["outcome"], "completed");
                    }
                    break;
                }
            }
        }
        assert_eq!(samples.load(Ordering::SeqCst), usize::from(turn_ready));
        let history = std::fs::read_to_string(root.path().join("thread.jsonl")).unwrap();
        assert_eq!(history.contains("image_user_message_submitted"), turn_ready);
        client.ask(Command::Close).await.unwrap();
        time(host).await.unwrap().unwrap();
    }
}

#[path = "image_steering_tests.rs"]
mod image_steering_tests;

#[tokio::test]
async fn policy_management_wire_is_live_and_failed_persistent_answer_preserves_pending() {
    let root = tempfile::tempdir().unwrap();
    let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
    store.save_prefix(&["git".into(), "status".into()]).unwrap();
    let (transport, mut client) = Peer::pair();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(store.clone());
    let starts = Arc::new(AtomicUsize::new(0));
    let port = SessionPort::new(approval_agent(&broker, starts.clone(), false));
    let host = tokio::spawn(server::serve(transport, Some(port), || async {
        Err("unexpected")
    }));
    client
        .ask(Command::Hello { version: VERSION })
        .await
        .unwrap();
    let snapshot = client.ask(Command::PolicySnapshot).await.unwrap();
    let id = snapshot["rules"][0]["id"].as_str().unwrap().to_owned();
    client
        .ask(Command::SetPolicyRule {
            id: id.clone(),
            enabled: false,
        })
        .await
        .unwrap();
    assert!(!store.snapshot().rules[0].enabled);
    client
        .ask(Command::SetPolicyRule {
            id: id.clone(),
            enabled: true,
        })
        .await
        .unwrap();
    assert!(store.snapshot().rules[0].enabled);
    client
        .ask(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: "policy".into(),
            text: "fixture".into(),
        })
        .await
        .unwrap();
    let pending = loop {
        if let Frame::Approval { request } = client.next().await {
            break request;
        }
    };
    // This fixture is not a host-validated command prefix. A forged human wire decision
    // cannot manufacture one, and the still-live request can be answered normally.
    let request_id = pending["request_id"].as_u64().unwrap();
    assert!(
        client
            .ask(Command::Approval {
                request_id,
                decision: wire::HumanDecision::Persistent
            })
            .await
            .is_err()
    );
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    assert_eq!(broker.pending().len(), 1);
    // Management also works while a turn is waiting, without destroying the turn.
    assert_eq!(
        client.ask(Command::PolicySnapshot).await.unwrap()["rules"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    client
        .ask(Command::Approval {
            request_id,
            decision: wire::HumanDecision::Session,
        })
        .await
        .unwrap();
    loop {
        if let Frame::Event { event, .. } = client.next().await {
            if event["type"] == "turn_result" {
                break;
            }
        }
    }
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    client.ask(Command::RemovePolicyRule { id }).await.unwrap();
    assert!(store.snapshot().rules.is_empty());
    client.ask(Command::Close).await.unwrap();
    time(host).await.unwrap().unwrap();
}

/// Production ToolRegistry admission and broker, with a side-effect-free execution sink.
/// No tested shell text is sent to an OS process.
struct PolicyCommandSink {
    registry: clew::ToolRegistry,
    starts: Arc<AtomicUsize>,
}
impl ToolExecutor for PolicyCommandSink {
    fn approval_session(&self) -> Option<&ApprovalSession> {
        self.registry.approval_session()
    }
    fn prepare_authorization(
        &mut self,
        name: &str,
        args: &str,
        context: &ToolCallContext<'_>,
        cancellation: TurnCancellation,
    ) -> Option<ToolAuthorizationFuture> {
        self.registry
            .prepare_authorization(name, args, context, cancellation)
    }
    fn prepare(&mut self, name: &str, _: &str) -> ToolJob {
        assert_eq!(name, "run_command");
        let starts = self.starts.clone();
        Box::new(move |_| {
            starts.fetch_add(1, Ordering::SeqCst);
            ToolResult::success("isolated command sink")
        })
    }
}

#[tokio::test]
async fn production_policy_stdio_persistent_prefix_hot_reload_and_compound_forbidden() {
    let root = tempfile::tempdir().unwrap();
    let repository_path = root.path().join("repo");
    std::fs::create_dir(&repository_path).unwrap();
    let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
    std::fs::create_dir(store.path()).unwrap();
    std::fs::write(store.path().join("fixture.rules"), "prefix_rule(pattern=[\"git\",\"status\"], decision=\"prompt\")\nprefix_rule(pattern=[\"git\",\"reset\",\"--hard\"], decision=\"forbidden\")\n").unwrap();
    let prompt = store
        .snapshot()
        .rules
        .iter()
        .find(|rule| rule.decision == clew::execpolicy::Decision::Prompt)
        .unwrap()
        .id
        .clone();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(store.clone());
    let starts = Arc::new(AtomicUsize::new(0));
    let repository = clew::RepositoryBinding::new(&repository_path).unwrap();
    let permissions = clew::permissions::PermissionSettings::default()
        .resolve(repository.root(), &[])
        .unwrap();
    let registry = clew::ToolRegistry::new(repository)
        .with_permissions(permissions)
        .unwrap()
        .with_approvals(broker.session("thread", "session"));
    let call = |command: &str| {
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("policy-call"),
            "run_command",
            json!({"command":command}).to_string(),
        ))
    };
    let model = ModelFixture(
        [
            call("git status --short"),
            ModelResponse::final_text("first"),
            call("git status -sb"),
            ModelResponse::final_text("second"),
            call("git status --short; git reset --hard"),
            ModelResponse::final_text("third"),
        ]
        .into_iter()
        .collect(),
    );
    let agent = Agent::with_tool_executor(
        model,
        PolicyCommandSink {
            registry,
            starts: starts.clone(),
        },
        AgentLimits::new(3, 2_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let (transport, mut client) = Peer::pair();
    let host = tokio::spawn(server::serve(
        transport,
        Some(SessionPort::new(agent)),
        || async { Err("unexpected") },
    ));
    client
        .ask(Command::Hello { version: VERSION })
        .await
        .unwrap();
    for turn in 0..3 {
        client
            .ask(Command::Start {
                desktop_user: false,
                skills: vec![],
                input_id: format!("policy-{turn}"),
                text: "fixture".into(),
            })
            .await
            .unwrap();
        let mut approvals = 0;
        let mut forbidden = false;
        loop {
            match time(client.next()).await {
                Frame::Approval { request } => {
                    assert_eq!(turn, 0, "later command must not ask");
                    approvals += 1;
                    assert_eq!(request["persistent_prefix"], json!(["git", "status"]));
                    client
                        .ask(Command::Approval {
                            request_id: request["request_id"].as_u64().unwrap(),
                            decision: wire::HumanDecision::Persistent,
                        })
                        .await
                        .unwrap();
                }
                Frame::Event { event, .. } => {
                    if event.to_string().contains("forbidden")
                        || event.to_string().contains("Forbidden")
                    {
                        forbidden = true;
                    }
                    if event["type"] == "turn_result" {
                        break;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(approvals, usize::from(turn == 0));
        assert_eq!(starts.load(Ordering::SeqCst), (turn + 1).min(2));
        if turn == 0 {
            assert!(
                std::fs::read_to_string(store.path().join("default.rules"))
                    .unwrap()
                    .contains("status")
            );
            // A newly saved allow does NOT override the user's prompt rule.
            assert_eq!(
                store
                    .snapshot()
                    .evaluate(
                        &["git".into(), "status".into(), "-sb".into()],
                        clew::execpolicy::Decision::Allow
                    )
                    .decision,
                clew::execpolicy::Decision::Prompt
            );
            client
                .ask(Command::RemovePolicyRule { id: prompt.clone() })
                .await
                .unwrap();
        }
        if turn == 2 {
            assert!(forbidden);
        }
    }
    let reopened = clew::execpolicy::PolicyStore::new(store.path());
    assert_eq!(
        reopened
            .snapshot()
            .evaluate(
                &["git".into(), "status".into(), "-sb".into()],
                clew::execpolicy::Decision::Prompt
            )
            .decision,
        clew::execpolicy::Decision::Allow
    );
    client.ask(Command::Close).await.unwrap();
    time(host).await.unwrap().unwrap();
}

#[tokio::test]
async fn production_policy_all_modes_allow_cleanup_and_forbid_compound() {
    for mode in [
        ApprovalMode::Ask,
        ApprovalMode::Auto,
        ApprovalMode::FullAccess,
    ] {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
        std::fs::create_dir(store.path()).unwrap();
        std::fs::write(store.path().join("default.rules"),"prefix_rule(pattern=['rm','-rf','target'])\nprefix_rule(pattern=['git','reset','--hard'],decision='forbidden')").unwrap();
        let broker = ApprovalBroker::new(mode, 8);
        broker.bind_policy_store(store);
        let binding = clew::RepositoryBinding::new(&repo).unwrap();
        let permissions = clew::permissions::PermissionSettings::default()
            .resolve(binding.root(), &[])
            .unwrap();
        let registry = clew::ToolRegistry::new(binding)
            .with_permissions(permissions)
            .unwrap()
            .with_approvals(broker.session("thread", "session"));
        let starts = Arc::new(AtomicUsize::new(0));
        let calls = [
            "rm -rf target",
            "bash -lc 'rm -rf target'",
            "git status; git reset --hard",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            ToolCallIntent::new(
                ProviderCallId::new(format!("all-modes-{i}")),
                "run_command",
                json!({"command":c}).to_string(),
            )
        });
        let model = ModelFixture(
            [
                ModelResponse::tool_calls(calls).unwrap(),
                ModelResponse::final_text("done"),
            ]
            .into_iter()
            .collect(),
        );
        let mut agent = Agent::with_tool_executor(
            model,
            PolicyCommandSink {
                registry,
                starts: starts.clone(),
            },
            AgentLimits::new(3, 2_000_000).unwrap(),
            SessionIdentity::new("thread", "session").unwrap(),
        );
        time(agent.run_turn("fixture")).await.unwrap();
        assert_eq!(starts.load(Ordering::SeqCst), 2, "{mode:?}");
        assert!(broker.pending().is_empty());
    }
}

#[tokio::test]
async fn policy_source_editor_stdio_arbitrary_rule_and_stale_revision() {
    use clew::execpolicy::Decision as RuleDecision;
    let root = tempfile::tempdir().unwrap();
    let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
    let (transport, mut client) = Peer::pair();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    broker.bind_policy_store(store.clone());
    let starts = Arc::new(AtomicUsize::new(0));
    let port = SessionPort::new(approval_agent(&broker, starts.clone(), false));
    let host = tokio::spawn(server::serve(transport, Some(port), || async {
        Err("unexpected")
    }));
    client
        .ask(Command::Hello { version: VERSION })
        .await
        .unwrap();
    let name = "manual.rules".to_owned();
    let open = || Command::ReadPolicyFile { name: name.clone() };
    let save = |revision: &str, content: &str| Command::SavePolicyFile {
        name: name.clone(),
        revision: revision.into(),
        content: content.into(),
    };
    let first = client.ask(open()).await.unwrap();
    let rev = first["file"]["revision"].as_str().unwrap();
    let allow = "prefix_rule(pattern=['rm'],decision='allow')";
    let deny = "prefix_rule(pattern=['rm'],decision='forbidden')";
    let argv = ["rm".into(), "fixture".into()];
    let result = client.ask(save(rev, allow)).await.unwrap();
    assert_eq!(result["snapshot"]["rules"][0]["decision"], "allow");
    assert_eq!(
        store
            .snapshot()
            .evaluate(&argv, RuleDecision::Prompt)
            .decision,
        RuleDecision::Allow
    );
    assert!(client.ask(save(rev, deny)).await.unwrap()["problem"].is_string());
    let current = client.ask(open()).await.unwrap();
    let rev = current["file"]["revision"].as_str().unwrap();
    assert!(client.ask(save(rev, "prefix_rule(!")).await.unwrap()["problem"].is_string());
    assert_eq!(store.read_file(&name).unwrap().content, allow);
    client.ask(save(rev, deny)).await.unwrap();
    assert_eq!(
        store
            .snapshot()
            .evaluate(&argv, RuleDecision::Allow)
            .decision,
        RuleDecision::Forbidden
    );
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    client.ask(Command::Close).await.unwrap();
    time(host).await.unwrap().unwrap();
}
