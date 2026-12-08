use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, JsonlThreadStore, RepositoryBinding, RestoredConversationEntry,
    SessionIdentity, ThreadDisplayEntry, ThreadToolCall,
};
use serde_json::{Value, json};

mod support;
use support::ScriptedModel;

struct Case(PathBuf);

impl Case {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cba-recovery-display-{}-{unique}",
            std::process::id()
        ));
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let binding = RepositoryBinding::new(&repo).unwrap();
        drop(JsonlThreadStore::create(root.join("thread.jsonl"), "thread", &binding).unwrap());
        Self(root)
    }

    fn log(&self) -> PathBuf {
        self.0.join("thread.jsonl")
    }

    fn append(&self, events: Vec<(Option<&str>, Value)>) {
        let mut text = fs::read_to_string(self.log()).unwrap();
        let mut sequence = text.lines().count() as u64;
        for (session, event) in events {
            sequence += 1;
            let mut record = json!({"schema_version":1,"sequence":sequence,"thread_id":"thread"});
            if let Some(session) = session {
                record["session_id"] = json!(session);
                record["turn_id"] = json!(1);
                record["step_id"] = json!(1);
            }
            record
                .as_object_mut()
                .unwrap()
                .extend(event.as_object().unwrap().clone());
            text.push_str(&serde_json::to_string(&record).unwrap());
            text.push('\n');
        }
        fs::write(self.log(), text).unwrap();
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn calls(names: &[&str]) -> Value {
    json!({"event":"function_call_batch", "calls":names.iter().enumerate().map(|(index, name)| json!({
        "call_id":index+1,"provider_call_id":format!("provider-{index}"),"tool_name":name,
        "arguments":format!("{{\"path\":\"{name}.rs\"}}")
    })).collect::<Vec<_>>()})
}

fn tools(store: &JsonlThreadStore) -> Vec<ThreadToolCall> {
    store
        .display_history()
        .iter()
        .filter_map(|entry| match entry {
            ThreadDisplayEntry::ToolCall(tool) => Some(tool.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn scoped_tool_facts_survive_checkpoint_partial_results_and_repeated_recovery() {
    let case = Case::new();
    case.append(vec![
        (Some("old"), json!({"event":"turn_started"})),
        (Some("old"), json!({"event":"user_message","content":"first question"})),
        (Some("old"), calls(&["read_file"])),
        (Some("old"), json!({"event":"function_call_output","call_id":1,"content":"old error","is_error":true})),
        (Some("old"), json!({"event":"assistant_message","content":"successful answer despite tool failure"})),
        (Some("old"), json!({"event":"turn_completed"})),
        (None, json!({"event":"compaction_checkpoint","compacted_through_sequence":7,"summary":"checkpoint summary"})),
        (Some("later"), json!({"event":"turn_started"})),
        (Some("later"), json!({"event":"user_message","content":"second question"})),
        (Some("later"), calls(&["search_text", "find_files"])),
        (Some("later"), json!({"event":"function_call_output","call_id":1,"content":"later real output","is_error":false})),
    ]);
    let store = JsonlThreadStore::open(case.log()).unwrap();
    let history = tools(&store);
    assert_eq!(history.len(), 3);
    assert_eq!(
        (
            history[0].sequence,
            history[1].sequence,
            history[2].sequence
        ),
        (4, 11, 11)
    );
    assert_eq!((history[0].call_id, history[1].call_id), (1, 1));
    assert_eq!(history[0].session_id, "old");
    assert_eq!(history[1].session_id, "later");
    assert_eq!(history[0].output.as_deref(), Some("old error"));
    assert!(history[0].is_error && !history[0].outcome_unknown);
    assert_eq!(history[1].output.as_deref(), Some("later real output"));
    assert!(!history[1].is_error);
    assert!(history[2].outcome_unknown && history[2].is_error);
    assert!(
        history[2]
            .output
            .as_ref()
            .unwrap()
            .contains("CallOutcomeUnknown")
    );
    assert_eq!(history[2].step_id, Some(1));
    assert_eq!(history[2].turn_id, 1);
    assert!(store.display_history().iter().any(|entry| matches!(
        entry,
        ThreadDisplayEntry::AssistantMessage {
            delivered: true,
            ..
        }
    )));
    assert_eq!(store.recovery_events().len(), 2);
    drop(store);

    let repaired_log = fs::read_to_string(case.log()).unwrap();
    let store = JsonlThreadStore::open(case.log()).unwrap();
    assert!(store.recovery_events().is_empty());
    assert_eq!(tools(&store), history);
    let agent = Agent::new(
        ScriptedModel::respond_with("must not sample"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("thread", "current").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let view = agent.restored_session_view();
    assert_eq!(view.history_entries, 5);
    assert_eq!(
        view.conversation
            .iter()
            .filter(|entry| matches!(entry, RestoredConversationEntry::ToolCall(_)))
            .count(),
        3
    );
    assert!(agent.trace_records().is_empty());
    assert_eq!(fs::read_to_string(case.log()).unwrap(), repaired_log);
}

#[test]
fn undelivered_answer_and_cancelled_turn_remain_explicit() {
    let case = Case::new();
    case.append(vec![
        (Some("cancelled"), json!({"event":"turn_started"})),
        (
            Some("cancelled"),
            json!({"event":"user_message","content":"cancel question"}),
        ),
        (Some("cancelled"), json!({"event":"turn_cancelled"})),
        (Some("interrupted"), json!({"event":"turn_started"})),
        (
            Some("interrupted"),
            json!({"event":"user_message","content":"unfinished question"}),
        ),
        (
            Some("interrupted"),
            json!({"event":"assistant_message","content":"not delivered"}),
        ),
    ]);
    let store = JsonlThreadStore::open(case.log()).unwrap();
    assert!(
        store
            .display_history()
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::TurnCancelled))
    );
    assert!(store.display_history().iter().any(|entry| matches!(
        entry,
        ThreadDisplayEntry::AssistantMessage {
            delivered: false,
            ..
        }
    )));
    assert!(
        store
            .display_history()
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::Interrupted))
    );
    assert!(tools(&store).is_empty());
}
