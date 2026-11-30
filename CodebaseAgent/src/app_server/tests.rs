#![cfg(unix)]
use super::*;
use codebase_agent::{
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
            .respond(id, codebase_agent::approvals::Decision::Approved)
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
