//! Real transport admission and durable receipts, without a user account.
use super::*;
use clew::{JsonlThreadStore, NoCompactor, PreparedTurn, RepositoryBinding};
use tokio::sync::Notify;

struct HeldVisualModel {
    ready: bool,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    histories: Arc<std::sync::Mutex<Vec<Vec<clew::HistoryEntry>>>>,
}
impl Model for HeldVisualModel {
    fn supports_user_images(&self) -> bool {
        self.ready
    }
    async fn sample(&mut self, r: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.histories.lock().unwrap().push(r.history().to_vec());
        if self.histories.lock().unwrap().len() == 1 {
            self.entered.notify_one();
            self.release.notified().await;
        }
        Ok(ModelResponse::final_text("safe request complete"))
    }
}
fn picture() -> String {
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[20, 40, 60])
        .unwrap();
    clew::user_image::PreparedUserImage::prepare(&bytes)
        .unwrap()
        .data_url()
}

#[tokio::test]
async fn steer_images_wire_checks_frozen_model_identity_and_durable_receipt() {
    for (before, ready) in [(false, true), (true, false)] {
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let histories = Arc::default();
        let model = |ready| HeldVisualModel {
            ready,
            entered: entered.clone(),
            release: release.clone(),
            histories: Arc::clone(&histories),
        };
        let current = model(ready);
        let mut current = Some(current);
        let agent = Agent::new(
            model(before),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("visual-wire", "session").unwrap(),
        )
        .with_thread_store(
            JsonlThreadStore::create(
                fixture.path().join("thread.jsonl"),
                "visual-wire",
                &RepositoryBinding::new(&repo).unwrap(),
            )
            .unwrap(),
        )
        .unwrap()
        .with_turn_preparation(move |_| {
            Ok(Some(PreparedTurn {
                notice: None,
                model: current.take().unwrap(),
                compactor: NoCompactor,
                limits: AgentLimits::new(1, 1_000_000).unwrap(),
                model_request_timing: None,
                usage_model_identity: None,
            }))
        });
        let (transport, mut peer) = Peer::pair();
        let host = tokio::spawn(server::serve(
            transport,
            Some(SessionPort::new(agent)),
            || async { Err("unexpected") },
        ));
        peer.ask(Command::Hello { version: VERSION }).await.unwrap();
        peer.ask(Command::Start {
            input_id: "first".into(),
            text: "initial text".into(),
            skills: vec![],
            desktop_user: false,
        })
        .await
        .unwrap();
        time(entered.notified()).await;
        let mut turn = None;
        while turn.is_none() {
            if let Frame::Event { event, .. } = peer.next().await {
                if event["type"] == "turn_started" {
                    turn = event["turn"].as_u64();
                }
            }
        }
        let turn = turn.unwrap();
        let command = |turn, id: &str, text: &str| Command::SteerImages {
            turn,
            input_id: id.into(),
            text: text.into(),
            skills: vec![],
            images: vec![wire::WireUserImage(picture())],
        };
        assert_eq!(
            peer.ask(command(turn + 1, "wrong", "bad"))
                .await
                .unwrap_err(),
            "turn_mismatch"
        );
        let ack = peer.ask(command(turn, "image-1", "")).await;
        if ready {
            assert_eq!(ack.unwrap()["accepted"], true);
            assert_eq!(
                peer.ask(command(turn, "image-1", "duplicate"))
                    .await
                    .unwrap_err(),
                "steer_rejected"
            );
            assert_eq!(
                peer.ask(command(turn, "image-2", "mixed")).await.unwrap()["accepted"],
                true
            );
            for id in ["image-3", "image-4"] {
                assert_eq!(
                    peer.ask(command(turn, id, "fill remaining image budget"))
                        .await
                        .unwrap()["accepted"],
                    true
                );
            }
            assert_eq!(
                peer.ask(command(turn, "over-budget", "fifth"))
                    .await
                    .unwrap_err(),
                "turn_image_budget_exceeded"
            );
            assert_eq!(
                peer.ask(Command::Steer {
                    turn,
                    input_id: "over-budget".into(),
                    text: "text still works".into(),
                    skills: vec![]
                })
                .await
                .unwrap()["accepted"],
                true
            );
        } else {
            assert_eq!(ack.unwrap_err(), "model_images_unsupported");
        }
        // No ongoing request is rewritten, and ACK is not a recorded-input receipt.
        assert_eq!(histories.lock().unwrap().len(), 1);
        assert!(
            !std::fs::read_to_string(fixture.path().join("thread.jsonl"))
                .unwrap()
                .contains("image_user_message_submitted")
        );
        release.notify_one();
        let mut recorded = vec![];
        loop {
            if let Frame::Event { event, .. } = peer.next().await {
                if event["type"] == "input_recorded"
                    && event["input_id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with("image-"))
                {
                    assert_eq!(event["turn"], turn);
                    assert_eq!(event["attachments"].as_array().unwrap().len(), 1);
                    recorded.push(event["input_id"].clone());
                }
                if event["type"] == "turn_result" {
                    assert_eq!(event["outcome"], "completed");
                    break;
                }
            }
        }
        assert_eq!(recorded.len(), if ready { 4 } else { 0 });
        assert_eq!(histories.lock().unwrap().len(), if ready { 2 } else { 1 });
        let log = std::fs::read_to_string(fixture.path().join("thread.jsonl")).unwrap();
        assert_eq!(
            log.matches("image_user_message_submitted").count(),
            if ready { 4 } else { 0 }
        );
        assert!(!log.contains("base64"));
        peer.ask(Command::Close).await.unwrap();
        time(host).await.unwrap().unwrap();
        assert!(JsonlThreadStore::open(fixture.path().join("thread.jsonl")).is_ok());
    }
}
