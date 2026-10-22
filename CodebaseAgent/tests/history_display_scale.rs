use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, JsonlThreadStore, ModelResponse, RepositoryBinding, SessionIdentity,
    ThreadDisplayEntry,
};

mod support;
use support::ScriptedModel;

const SEGMENTS: usize = 5;
const TURNS_PER_SEGMENT: usize = 100;

struct TemporaryCase {
    root: PathBuf,
}

impl TemporaryCase {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-history-scale-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn repository(&self) -> PathBuf {
        self.root.join("repository")
    }

    fn thread_log(&self) -> PathBuf {
        self.root.join("thread.jsonl")
    }
}

impl Drop for TemporaryCase {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn create_repository(path: &Path) -> RepositoryBinding {
    fs::create_dir_all(path).unwrap();
    fs::write(path.join("mission.txt"), "fictional mission\n").unwrap();
    RepositoryBinding::new(path).unwrap()
}

#[tokio::test]
async fn five_hundred_turns_and_repeated_checkpoints_restore_as_one_timeline() {
    let case = TemporaryCase::new();
    let repository = create_repository(&case.repository());
    drop(JsonlThreadStore::create(case.thread_log(), "thread-scale", &repository).unwrap());

    for segment in 0..SEGMENTS {
        let store = JsonlThreadStore::open(case.thread_log()).unwrap();
        let identity = SessionIdentity::new("thread-scale", format!("session-{segment}")).unwrap();
        let mut agent = Agent::new(
            ScriptedModel::from_responses(
                (0..TURNS_PER_SEGMENT).map(|_| ModelResponse::final_text("acknowledged")),
            ),
            AgentLimits::new(1, 16 * 1024 * 1024).unwrap(),
            identity,
        )
        .with_thread_store(store)
        .unwrap();

        for offset in 0..TURNS_PER_SEGMENT {
            let turn = segment * TURNS_PER_SEGMENT + offset;
            agent
                .run_turn(format!("scale-message-{turn:04}"))
                .await
                .unwrap();
        }
        drop(agent);

        let mut store = JsonlThreadStore::open(case.thread_log()).unwrap();
        store
            .compact(format!("summary-after-segment-{segment}"))
            .unwrap();
    }

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    let display = recovered.display_history();
    let user_messages = display
        .iter()
        .filter(|entry| matches!(entry, ThreadDisplayEntry::UserMessage(_)))
        .count();
    let assistant_messages = display
        .iter()
        .filter(|entry| matches!(entry, ThreadDisplayEntry::AssistantMessage { .. }))
        .count();
    let checkpoints = display
        .iter()
        .filter(|entry| matches!(entry, ThreadDisplayEntry::CompactionCheckpoint { .. }))
        .count();

    assert_eq!(user_messages, SEGMENTS * TURNS_PER_SEGMENT);
    assert_eq!(assistant_messages, SEGMENTS * TURNS_PER_SEGMENT);
    assert_eq!(checkpoints, SEGMENTS);
    assert_eq!(recovered.history_len(), 1);
    assert!(display.iter().any(
        |entry| matches!(entry, ThreadDisplayEntry::UserMessage(content) if content == "scale-message-0000")
    ));
    assert!(display.iter().any(
        |entry| matches!(entry, ThreadDisplayEntry::UserMessage(content) if content == "scale-message-0499")
    ));
}

/// File construction is outside measurements. Repeat real serialized Turn facts
/// with new sequence/Turn identities, avoiding 10,000 fsyncs in benchmark setup.
#[tokio::test]
#[ignore = "offline release performance probe; includes warm filesystem cache"]
async fn large_history_recovery_benchmark() {
    use std::time::Instant;
    let case = TemporaryCase::new();
    let repository = create_repository(&case.repository());
    let store = JsonlThreadStore::create(case.thread_log(), "thread-scale", &repository).unwrap();
    let mut agent = Agent::new(
        ScriptedModel::from_responses([ModelResponse::final_text(
            "中文 English 🙂 evidence\n".repeat(40),
        )]),
        AgentLimits::new(1, 64 * 1024 * 1024).unwrap(),
        SessionIdentity::new("thread-scale", "session-scale").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("研究调用关系").await.unwrap();
    drop(agent);
    let template: Vec<serde_json::Value> = fs::read_to_string(case.thread_log())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for turns in [500, 5_000, 10_000] {
        let mut output = format!("{}\n", template[0]);
        let mut sequence = 1u64;
        for turn in 1..=turns {
            for record in &template[1..] {
                let mut record = record.clone();
                sequence += 1;
                record["sequence"] = sequence.into();
                record["turn_id"] = turn.into();
                output.push_str(&record.to_string());
                output.push('\n');
            }
        }
        fs::write(case.thread_log(), output.as_bytes()).unwrap();
        let mut samples = Vec::new();
        for _ in 0..5 {
            let start = Instant::now();
            let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
            let display = recovered.display_history();
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(
                display
                    .iter()
                    .filter(|entry| matches!(entry, ThreadDisplayEntry::UserMessage(_)))
                    .count(),
                turns
            );
            assert_eq!(recovered.history_len(), turns * 2);
        }
        samples.sort_by(f64::total_cmp);
        println!(
            "{}",
            serde_json::json!({"benchmark":"large_history_recovery","profile":if cfg!(debug_assertions){"debug"}else{"release"}, "turns":turns,"file_bytes":output.len(),"samples":5,"p50_ms":samples[2],"p95_ms":samples[4],"max_ms":samples[4]})
        );
    }
}
