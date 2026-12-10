//! Exercise the idle server scheduler without a provider or platform-specific pipes.
use super::*;
use clew::collaboration_input::{
    CollaborationInbox, CollaborationKind, CollaborationMessage, CollaborationSource,
};
use clew::{Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, SessionIdentity};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Capture(Arc<Mutex<Vec<ModelRequest>>>);
impl Model for Capture {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.lock().unwrap().push(request);
        Ok(ModelResponse::final_text("handled"))
    }
}

struct ChildModel(Arc<tokio::sync::Notify>);
impl Model for ChildModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.notified().await;
        Ok(ModelResponse::final_text("completed"))
    }
}

fn deliver(inbox: &CollaborationInbox, id: &str, kind: CollaborationKind) {
    inbox
        .send(CollaborationMessage {
            id: id.into(),
            source: CollaborationSource {
                thread_id: "child".into(),
                session_id: "child-session".into(),
                turn_id: Some(1),
            },
            kind,
            content: id.into(),
            trigger_ids: vec![],
        })
        .unwrap();
}

#[tokio::test]
async fn idle_parent_result_automatically_starts_regular_turn_and_consumes_inbox() {
    for metadata_only in [false, true] {
        idle_parent_result(metadata_only).await;
    }
}

async fn idle_parent_result(metadata_only: bool) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let peer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (host, _) = listener.accept().unwrap();
    let transport =
        server::Transport::attach(std::io::BufReader::new(host.try_clone().unwrap()), host)
            .unwrap();
    peer.set_nonblocking(true).unwrap();
    let (read, mut write) = tokio::net::TcpStream::from_std(peer).unwrap().into_split();
    let mut read = tokio::io::BufReader::new(read);
    let mut children =
        clew::subagents::SubagentRuntime::new("parent", 1, clew::ToolExecutionRuntime::new(2));
    let inbox = children.parent_inbox();
    let release = Arc::new(tokio::sync::Notify::new());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let agent = Agent::new(
        Capture(requests.clone()),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "session").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    let task = tokio::spawn(server::serve(
        transport,
        Some(SessionPort::new(agent)),
        || async { Err("unexpected") },
    ));
    wire::write_frame(
        &mut write,
        &wire::Request {
            id: 1,
            command: if metadata_only {
                wire::Command::HelloIdentity {
                    version: wire::VERSION,
                }
            } else {
                wire::Command::Hello {
                    version: wire::VERSION,
                }
            },
        },
    )
    .await
    .unwrap();
    let _: wire::Frame = wire::read_frame(&mut read).await.unwrap().unwrap();
    children
        .create(
            "child task",
            SessionIdentity::new("child", "child-session").unwrap(),
            clew::TurnInput::new("assignment", "work").unwrap(),
            |identity| {
                Ok(Agent::new(
                    ChildModel(release.clone()),
                    AgentLimits::new(2, 1_000_000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    deliver(&inbox, "progress", CollaborationKind::Message);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        requests.lock().unwrap().is_empty(),
        "ordinary messages must not wake idle parents"
    );
    // The real child driver commits its terminal state and delivers kind: result.
    release.notify_one();
    if metadata_only {
        let event = next_matching(&mut read, |f| {
            matches!(f, wire::Frame::Event { event, .. }
            if event["type"] == "collaboration_result_offer" && event["result_id"].is_string())
        })
        .await;
        let wire::Frame::Event { event, .. } = event else {
            unreachable!()
        };
        let result_id = event["result_id"].as_str().unwrap().to_owned();
        assert!(
            requests.lock().unwrap().is_empty(),
            "offer is not an executed turn"
        );
        for (id, name, accepted) in [(10, "not-current", false), (11, "session", true)] {
            wire::write_frame(
                &mut write,
                &wire::Request {
                    id,
                    command: wire::Command::ResumeCollaborationResult {
                        session: name.into(),
                        result_id: result_id.clone(),
                    },
                },
            )
            .await
            .unwrap();
            let response = next_matching(
                &mut read,
                |f| matches!(f, wire::Frame::Response { id: n, .. } if *n == id),
            )
            .await;
            assert!(
                matches!(response, wire::Frame::Response { result: Ok(body), .. } if body["accepted"] == accepted)
            );
        }
    }
    let completed = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(wire::Frame::Event { event, .. }) =
                wire::read_frame(&mut read).await.unwrap()
                && event["type"] == "turn_result"
            {
                break;
            }
        }
    })
    .await;
    // Always close the transport, including on the expected pre-fix timeout.
    wire::write_frame(
        &mut write,
        &wire::Request {
            id: 12,
            command: wire::Command::Close,
        },
    )
    .await
    .unwrap();
    next_matching(&mut read, |f| {
        matches!(f, wire::Frame::Response { id: 12, .. })
    })
    .await;
    tokio::io::AsyncWriteExt::shutdown(&mut write)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    children.shutdown().await;
    assert!(
        completed.is_ok(),
        "result delivery must wake the idle parent without user input"
    );
    assert_eq!(requests.lock().unwrap().len(), 1, "no duplicate wakeups");
    let requests = requests.lock().unwrap();
    let inputs = requests[0]
        .history()
        .iter()
        .filter_map(|entry| match entry {
            clew::HistoryEntry::Collaboration(message) => Some(message.model_content()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(inputs.len(), 2);
    assert!(
        inputs
            .iter()
            .all(|text| text.starts_with("[Collaboration input;")),
        "mailbox wake must not fabricate a human user input"
    );
    let captured = format!("{:?}", requests[0]);
    assert!(captured.contains("progress") && captured.contains("completed"));
    assert!(
        !inbox.has_pending(),
        "the Regular Turn must consume the mailbox"
    );
}

#[tokio::test]
async fn desktop_pending_queue_owns_the_idle_slot_before_result_followup() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let peer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (host, _) = listener.accept().unwrap();
    let transport =
        server::Transport::attach(std::io::BufReader::new(host.try_clone().unwrap()), host)
            .unwrap();
    peer.set_nonblocking(true).unwrap();
    let (read, mut write) = tokio::net::TcpStream::from_std(peer).unwrap().into_split();
    let mut read = tokio::io::BufReader::new(read);
    let inbox = CollaborationInbox::default();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let agent = Agent::new(
        Capture(requests.clone()),
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "session").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    let task = tokio::spawn(server::serve(
        transport,
        Some(SessionPort::new(agent)),
        || async { Err("unexpected") },
    ));
    wire::write_frame(
        &mut write,
        &wire::Request {
            id: 1,
            command: wire::Command::HelloIdentity {
                version: wire::VERSION,
            },
        },
    )
    .await
    .unwrap();
    let _: wire::Frame = wire::read_frame(&mut read).await.unwrap().unwrap();
    // Holding Start here models the GUI still writing its FIFO delivery to disk.
    deliver(
        &inbox,
        "result-while-local-queue-saves",
        CollaborationKind::Result,
    );
    let frame: wire::Frame =
        tokio::time::timeout(Duration::from_secs(3), wire::read_frame(&mut read))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    assert!(
        matches!(&frame, wire::Frame::Event { event, .. }
        if event["type"] == "collaboration_result_offer" && event["result_id"] == "result-while-local-queue-saves"),
        "host must offer the follow-up without starting while GUI owns dispatch: {frame:?}"
    );
    assert!(requests.lock().unwrap().is_empty());
    // GUI finishes the write, sends the same queued row, then receives its
    // normal completion. That user turn consumes the result as ordinary context.
    wire::write_frame(
        &mut write,
        &wire::Request {
            id: 2,
            command: wire::Command::Start {
                input_id: "original-fifo-id".into(),
                text: "original FIFO input".into(),
                skills: vec![],
                desktop_user: true,
            },
        },
    )
    .await
    .unwrap();
    next_matching(&mut read, |f| {
        matches!(f, wire::Frame::Event { event, .. }
        if event["type"] == "turn_result" && event["outcome"] == "completed")
    })
    .await;
    wire::write_frame(
        &mut write,
        &wire::Request {
            id: 3,
            command: wire::Command::ResumeCollaborationResult {
                session: "session".into(),
                result_id: "result-while-local-queue-saves".into(),
            },
        },
    )
    .await
    .unwrap();
    let check = next_matching(&mut read, |f| {
        matches!(f, wire::Frame::Response { id: 3, .. })
    })
    .await;
    assert!(
        matches!(check, wire::Frame::Response { result: Ok(body), .. } if body["accepted"] == false)
    );
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let history = format!("{:?}", requests[0].history());
    assert!(
        history.contains("original FIFO input")
            && history.contains("result-while-local-queue-saves")
    );
    drop(requests);
    wire::write_frame(
        &mut write,
        &wire::Request {
            id: 4,
            command: wire::Command::Close,
        },
    )
    .await
    .unwrap();
    next_matching(&mut read, |f| {
        matches!(f, wire::Frame::Response { id: 4, .. })
    })
    .await;
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

async fn next_matching(
    read: &mut (impl tokio::io::AsyncBufRead + Unpin),
    matched: impl Fn(&wire::Frame) -> bool,
) -> wire::Frame {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let frame = wire::read_frame(read).await.unwrap().unwrap();
            if matched(&frame) {
                return frame;
            }
        }
    })
    .await
    .expect("fixture frame arrives")
}
