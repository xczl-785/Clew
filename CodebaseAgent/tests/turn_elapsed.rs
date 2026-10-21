use codebase_agent::{
    Agent, AgentLimits, JsonlThreadStore, Model, ModelError, ModelRequest, ModelResponse,
    RepositoryBinding, SessionIdentity, TurnCancellation, TurnInput,
};

struct DelayedReply;
impl Model for DelayedReply {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        Ok(ModelResponse::final_text("done"))
    }
}

#[tokio::test]
async fn successful_turn_persists_elapsed_metadata_without_changing_answer() {
    for steering in [false, true] {
        let root = std::env::temp_dir().join(format!(
            "turn-elapsed-{}-{}-{steering}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repository = root.join("repository");
        std::fs::create_dir_all(&repository).unwrap();
        let binding = RepositoryBinding::new(repository).unwrap();
        let log = root.join("thread.jsonl");
        let store = JsonlThreadStore::create(&log, "thread", &binding).unwrap();
        let mut agent = Agent::new(
            DelayedReply,
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("thread", "session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        let answer = if steering {
            agent
                .run_turn_with_steering(
                    TurnInput::new("initial", "question").unwrap(),
                    &TurnCancellation::new(),
                )
                .await
                .unwrap()
        } else {
            agent.run_turn("question").await.unwrap()
        };
        assert_eq!(answer.content(), "done");
        let elapsed_ms = answer.elapsed_ms();
        assert!(
            elapsed_ms >= 20,
            "the runtime must measure actual model work"
        );
        drop(agent);
        let records = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        let completed = records
            .iter()
            .filter(|r| r["event"] == "turn_completed")
            .collect::<Vec<_>>();
        assert_eq!(completed.len(), 1);
        assert!(
            completed[0]["elapsed_ms"].as_u64().is_some(),
            "successful completion needs measured elapsed time"
        );
        assert_eq!(completed[0]["elapsed_ms"].as_u64(), Some(elapsed_ms));
        let restored = JsonlThreadStore::open(&log).unwrap();
        assert!(restored.display_history().iter().any(|entry| matches!(entry, codebase_agent::ThreadDisplayEntry::TurnCompleted { elapsed_ms: Some(value) } if *value == elapsed_ms)));
        drop(restored);
        let legacy = records
            .into_iter()
            .map(|mut record| {
                record.as_object_mut().unwrap().remove("elapsed_ms");
                serde_json::to_string(&record).unwrap()
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        std::fs::write(&log, legacy).unwrap();
        let restored = JsonlThreadStore::open(&log).unwrap();
        assert!(restored.display_history().iter().any(|entry| matches!(
            entry,
            codebase_agent::ThreadDisplayEntry::TurnCompleted { elapsed_ms: None }
        )));
        drop(restored);
        std::fs::remove_dir_all(root).unwrap();
    }
}
