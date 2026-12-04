//! Phase 0: final runtime requests captured by existing IPv4 loopback SSE fixtures.
//! Only synthetic messages and tokens are used; emit structure and optional
//! counts, not headers, JSON bodies, rules, arguments or account information.
use super::super::configured::wire_tests::{mock_sse_sequence, sse};
use super::*;
use crate::world_state::{WorldStateSectionId, WorldStateSnapshot};
use crate::{
    ConfiguredModelConfig, HistoryEntry, ModelAuth, ModelProtocol, ProductionModel,
    ProductionModelConfig, SdkModelConfig, SdkProvider, ToolSpec,
};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug)]
enum Route {
    OpenAiSdk,
    CustomChat,
    CustomResponses,
    DeepSeekResponses,
    #[cfg(not(windows))]
    Siwc,
}

const ROUTES: &[Route] = &[
    Route::OpenAiSdk,
    Route::CustomChat,
    Route::CustomResponses,
    Route::DeepSeekResponses,
    #[cfg(not(windows))]
    Route::Siwc,
];

const HOST_SYSTEM: &str = "Fixture fixed instruction.";
const ROOT_THREAD: &str = "synthetic-prefix-root";
const SDK_NAME: &str = "gpt-6.2-sol";

impl Route {
    fn chat(self) -> bool {
        matches!(self, Self::CustomChat)
    }

    fn has_openai_affinity(self) -> bool {
        match self {
            Self::OpenAiSdk | Self::CustomResponses => true,
            #[cfg(not(windows))]
            Self::Siwc => true,
            _ => false,
        }
    }

    fn host_role(self) -> &'static str {
        if matches!(self, Self::CustomChat | Self::DeepSeekResponses) {
            "system"
        } else {
            "developer"
        }
    }

    fn input_key(self) -> &'static str {
        if self.chat() { "messages" } else { "input" }
    }

    fn request_line(self) -> &'static str {
        if self.chat() {
            "POST /custom/v1/chat/completions HTTP/1.1"
        } else {
            "POST /custom/v1/responses HTTP/1.1"
        }
    }

    fn config(self, url: &str) -> ProductionModelConfig {
        let (name, sdk) = match self {
            Self::OpenAiSdk => (SDK_NAME, Some(SdkProvider::OpenAI)),
            Self::DeepSeekResponses => ("deepseek-v4-pro", Some(SdkProvider::DeepSeek)),
            Self::CustomChat | Self::CustomResponses => ("fixture-custom", None),
            #[cfg(not(windows))]
            Self::Siwc => unreachable!("SIWC uses its existing guarded test seam"),
        };
        let config = ConfiguredModelConfig::new(
            name,
            url,
            if sdk.is_some() {
                ModelAuth::Bearer("synthetic-loopback-key".into())
            } else {
                ModelAuth::None
            },
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({}),
        )
        .expect("synthetic configured transport")
        .with_protocol(if self.chat() {
            ModelProtocol::ChatCompletions
        } else {
            ModelProtocol::Responses
        });
        match sdk {
            Some(sdk) => ProductionModelConfig::Sdk(
                SdkModelConfig::new(sdk, config).expect("synthetic fixed SDK"),
            ),
            None => ProductionModelConfig::Custom(config),
        }
    }

    fn model(self, base: &str) -> ProductionModel {
        let url = url::Url::parse(base).expect("fixture URL");
        assert_eq!(url.scheme(), "http");
        assert!(matches!(url.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback()));
        #[cfg(not(windows))]
        if matches!(self, Self::Siwc) {
            let mut model = SiwcModel::new(
                SiwcModelConfig::with_source(
                    SDK_NAME.to_owned(),
                    TokenSource::Synthetic {
                        scope_id: "isolated-prefix-siwc".to_owned(),
                    },
                    Some("high".to_owned()),
                    Duration::from_secs(2),
                    Duration::from_secs(3),
                )
                .expect("guarded SIWC test source"),
            );
            model.endpoint = format!("{base}/responses");
            return ProductionModel::Siwc(model);
        }
        ProductionModel::new_fixed_target(self.config(base))
    }

    fn answer(self, index: usize, zero_cache: bool) -> String {
        self.reply(index, Some(zero_cache))
    }

    fn reply(self, index: usize, cache: Option<bool>) -> String {
        let (input_key, output_key, details_key) = if self.chat() {
            (
                "prompt_tokens",
                "completion_tokens",
                "prompt_tokens_details",
            )
        } else {
            ("input_tokens", "output_tokens", "input_tokens_details")
        };
        let usage = cache.map(|zero_cache| {
            let mut usage = json!({(input_key):23,(output_key):5,"total_tokens":28});
            if zero_cache {
                usage[details_key] = json!({"cached_tokens":0,"cache_write_tokens":0});
            }
            usage
        });
        if self.chat() {
            let response = json!({
                "id":format!("fixture-chat-{index}"),"object":"chat.completion.chunk",
                "choices":[{"index":0,"delta":{"role":"assistant","content":"Synthetic answer."},"finish_reason":"stop"}],
                "usage":usage
            });
            sse(response) + "data: [DONE]\n\n"
        } else {
            sse(json!({
                "type":"response.completed","response":{
                    "id":format!("fixture-response-{index}"),"status":"completed",
                    "output":[{"type":"message","id":format!("fixture-item-{index}"),"role":"assistant",
                        "content":[{"type":"output_text","text":"Synthetic answer.","annotations":[]}]}],
                    "usage":usage
                }
            }))
        }
    }
}

fn fixture_request(history: Vec<HistoryEntry>, tools: Vec<ToolSpec>) -> ModelRequest {
    ModelRequest::new(HOST_SYSTEM.to_owned(), history, tools)
        .with_cache_root_thread_id(Some(ROOT_THREAD.to_owned()))
        .with_conversation_thread_id(Some(ROOT_THREAD.to_owned()))
}

fn item_slots(route: Route, body: &Value) -> &[Value] {
    body[route.input_key()]
        .as_array()
        .expect("actual wire input")
}

fn lcp(left: &[Value], right: &[Value]) -> usize {
    left.iter().zip(right).take_while(|(a, b)| a == b).count()
}

fn slot(item: Option<&Value>) -> &str {
    item.and_then(|item| item["type"].as_str().or_else(|| item["role"].as_str()))
        .unwrap_or("<end>")
}

fn report(route: Route, scenario: &str, before: &Value, after: &Value) -> usize {
    let left = item_slots(route, before);
    let right = item_slots(route, after);
    let common = lcp(left, right);
    println!(
        "{route:?} {scenario}: model_equal={} affinity_present={} affinity_equal={} system_or_instructions_equal={} tools_equal={} {}_lcp={common} len={}/{} first_delta={}/{}",
        before["model"] == after["model"],
        before.get("prompt_cache_key").is_some(),
        before.get("prompt_cache_key") == after.get("prompt_cache_key"),
        if route.chat() {
            left.first() == right.first()
        } else {
            before["instructions"] == after["instructions"]
        },
        before["tools"] == after["tools"],
        route.input_key(),
        left.len(),
        right.len(),
        slot(left.get(common)),
        slot(right.get(common)),
    );
    common
}

async fn capture(
    route: Route,
    requests: Vec<ModelRequest>,
) -> (Vec<Value>, Vec<(Option<u64>, Option<u64>)>) {
    let replies = (0..requests.len())
        .map(|n| route.answer(n, n == 1))
        .collect();
    let (base, peer) = mock_sse_sequence(replies);
    let mut model = route.model(&base);
    let mut cache = Vec::new();
    for request in requests {
        let sample = model
            .sample_with_usage(request)
            .await
            .expect("loopback request accepted");
        let (_, usage) = sample.into_parts();
        let usage = usage.expect("fixture supplies overall usage");
        cache.push((
            usage.cached_input_tokens(),
            usage.cache_write_input_tokens(),
        ));
    }
    let body = read_capture(route, peer);
    (body, cache)
}

#[tokio::test]
async fn prefix_baseline_identical_and_single_world_state_change() {
    let mut initial = WorldStateSnapshot::default();
    initial.sections.insert(
        WorldStateSectionId::Capabilities,
        "First synthetic host capability.".to_owned(),
    );
    assert!(initial.update_from(Some(&initial)).is_none());
    let mut changed = initial.clone();
    changed.sections.insert(
        WorldStateSectionId::Capabilities,
        "Second synthetic host capability.".to_owned(),
    );
    let history = vec![
        HistoryEntry::WorldState(initial.full_update()),
        HistoryEntry::UserMessage("Synthetic prior user message.".to_owned()),
        HistoryEntry::AssistantMessage("Synthetic prior answer.".to_owned()),
        HistoryEntry::UserMessage("Synthetic current task.".to_owned()),
    ];
    let mut patched = history.clone();
    patched.push(HistoryEntry::WorldState(
        changed.update_from(Some(&initial)).unwrap(),
    ));
    let initial_request = fixture_request(
        history,
        vec![ToolSpec::new(
            "fixture_tool",
            "Synthetic static tool",
            json!({"type":"object"}),
        )],
    );
    let changed_request = fixture_request(patched, initial_request.tools().to_vec());

    for &route in ROUTES {
        let (wire, cache) = capture(
            route,
            vec![
                initial_request.clone(),
                initial_request.clone(),
                changed_request.clone(),
            ],
        )
        .await;
        assert!(wire[0] == wire[1], "{route:?} deterministic same request");
        let count = item_slots(route, &wire[0]).len();
        assert_eq!(report(route, "same", &wire[0], &wire[1]), count);
        assert_eq!(
            report(
                route,
                "single capability snapshot delta",
                &wire[0],
                &wire[2]
            ),
            count
        );
        assert_eq!(item_slots(route, &wire[2]).len(), count + 1);
        assert_eq!(
            item_slots(route, &wire[2])[count]["role"],
            route.host_role()
        );
        assert!(
            wire[0]["tools"] == wire[2]["tools"],
            "{route:?} existing tool declaration unchanged"
        );
        assert!(
            wire[0]["instructions"] == wire[2]["instructions"],
            "{route:?} instructions unchanged"
        );
        if route.has_openai_affinity() {
            assert_eq!(wire[0]["prompt_cache_key"], ROOT_THREAD);
        } else {
            assert!(wire[0].get("prompt_cache_key").is_none());
        }
        assert_eq!(cache[0], (None, None), "{route:?} missing cache signals");
        assert_eq!(
            cache[1],
            (Some(0), Some(0)),
            "{route:?} explicit reported zero cache signals"
        );
        println!(
            "{route:?} synthetic cache read/write: missing={:?} explicit_zero={:?}; no provider hit inference",
            cache[0], cache[1]
        );
    }
}

fn read_capture(route: Route, peer: std::thread::JoinHandle<Vec<(String, Value)>>) -> Vec<Value> {
    peer.join()
        .expect("all synthetic exchanges completed")
        .into_iter()
        .map(|(headers, body)| {
            assert_eq!(headers.lines().next(), Some(route.request_line()));
            body
        })
        .collect()
}

#[tokio::test]
async fn prefix_baseline_rules_are_frozen_in_session_then_early_only_change_after_rebuild() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, RepositoryBinding, SessionIdentity, ToolRegistry,
    };
    use std::fs;
    const BEFORE: &str = "Fixture_predecessor_rule";
    const AFTER: &str = "Fixture_successor_rule";

    for &route in ROUTES {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let instructions = repo.join("AGENTS.md");
        let log = root.path().join("before.jsonl");
        fs::write(&instructions, BEFORE).unwrap();
        let repo = RepositoryBinding::new(repo).unwrap();
        let tools = || {
            ToolRegistry::new(repo.clone())
                .with_project_instructions()
                .unwrap()
        };
        let limits = AgentLimits::new(1, 1024 * 1024).unwrap();
        let (base, peer) = mock_sse_sequence((0..4).map(|n| route.answer(n, false)).collect());
        let mut agent = Agent::with_tool_executor(
            route.model(&base),
            tools(),
            limits,
            SessionIdentity::new(ROOT_THREAD, "initial-local-writer").unwrap(),
        )
        .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
        .unwrap();
        agent.run_turn("Synthetic initial request.").await.unwrap();
        fs::write(&instructions, AFTER).unwrap();
        agent
            .run_turn("Synthetic same-Session request.")
            .await
            .unwrap();
        drop(agent);
        let persisted = fs::read_to_string(&log).unwrap();
        assert!(
            !persisted.contains(BEFORE) && !persisted.contains(AFTER),
            "rules are not Thread facts"
        );

        // Both resurrections see the identical durable snapshot and same task.
        // Only the chosen current rule file version differs.
        for (label, text) in [("control", BEFORE), ("changed", AFTER)] {
            let restored_file = root.path().join(format!("{label}.jsonl"));
            fs::copy(&log, &restored_file).unwrap();
            fs::write(&instructions, text).unwrap();
            let mut resumed = Agent::with_tool_executor(
                route.model(&base),
                tools(),
                limits,
                SessionIdentity::new(ROOT_THREAD, "fixture-resumed-writer").unwrap(),
            )
            .with_thread_store(JsonlThreadStore::open(&restored_file).unwrap())
            .unwrap();
            resumed
                .run_turn("Synthetic identical task after restore.")
                .await
                .unwrap();
        }
        let wire = read_capture(route, peer);
        let positions = usize::from(route.chat());
        let base_items = item_slots(route, &wire[0]);
        assert!(base_items[positions].to_string().contains(BEFORE));
        let same_session = item_slots(route, &wire[1]);
        assert!(same_session[positions].to_string().contains(BEFORE));
        assert!(!same_session.iter().any(|v| v.to_string().contains(AFTER)));
        assert_eq!(
            report(route, "same Session, rules file edited", &wire[0], &wire[1]),
            base_items.len()
        );

        let control = item_slots(route, &wire[2]);
        let changed = item_slots(route, &wire[3]);
        #[cfg(not(windows))]
        if matches!(route, Route::Siwc) {
            // The same native SIWC replay scope restores the accepted original
            // assistant item instead of formatting an anonymous text replacement.
            for items in [control, changed] {
                assert!(items.iter().any(|item| item["type"] == "message"
                    && item["id"] == "fixture-item-0"
                    && item["role"] == "assistant"));
            }
            println!(
                "Siwc isolated native replay: original assistant item retained in both restored requests"
            );
        }
        assert!(control[positions].to_string().contains(BEFORE));
        assert!(changed[positions].to_string().contains(AFTER));
        assert_eq!(control[positions]["role"], "user");
        assert_eq!(changed[positions]["role"], "user");
        assert_eq!(
            report(
                route,
                "same restored snapshot / rule file version only",
                &wire[2],
                &wire[3]
            ),
            positions
        );
        assert!(
            control[positions + 1..] == changed[positions + 1..],
            "{route:?} only the early rule item differs"
        );
        let mut without_rule_change = wire[2].clone();
        without_rule_change[route.input_key()][positions] = changed[positions].clone();
        assert!(
            without_rule_change == wire[3],
            "{route:?} every non-rule field/item is identical"
        );
    }
}

struct FixtureCatalog(std::sync::Arc<std::sync::atomic::AtomicUsize>);
const FIRST_TOOL: &str = "mcp__fixture__primary";
const NEW_TOOL: &str = "mcp__fixture__second";

impl crate::ToolExecutor for FixtureCatalog {
    fn specifications(&self) -> Vec<ToolSpec> {
        let version = self.0.load(std::sync::atomic::Ordering::SeqCst);
        let mut specs = vec![ToolSpec::new(
            "fixture_builtin",
            "Static synthetic tool",
            json!({"type":"object"}),
        )];
        if version < 3 {
            let key = if version == 2 {
                "changed_shape"
            } else {
                "original_shape"
            };
            specs.push(ToolSpec::new(
                FIRST_TOOL,
                "Synthetic first target",
                json!({
                    "type":"object","properties":{(key):{"type":"string"}},"required":[key],
                }),
            ));
        }
        if version > 0 {
            specs.push(ToolSpec::new(
                NEW_TOOL,
                "Synthetic added target",
                json!({"type":"object"}),
            ));
        }
        specs
    }
    fn mcp_runtime_view(&self) -> Option<crate::mcp::McpRuntimeView> {
        Some(std::sync::Arc::new(|| crate::mcp::McpRuntimeStatus::Ready))
    }
    fn prepare(&mut self, _: &str, _: &str) -> crate::ToolJob {
        panic!("catalog fixture does not start or call a real MCP server");
    }
}

fn catalog_item(items: &[Value], symbol: &str) -> bool {
    items.iter().any(|v| v.to_string().contains(symbol))
}

#[tokio::test]
async fn prefix_baseline_mcp_wire_uses_supported_native_dispatch_or_frozen_policy() {
    use crate::{Agent, AgentLimits, SessionIdentity};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    // This instance is never sampled. OpenAI's real official-route capability
    // gate must not be spoofed by applying a synthetic loopback origin.
    let official = Route::OpenAiSdk.config("https://api.openai.com/v1/");
    assert!(ProductionModel::new_fixed_target(official).supports_incremental_tool_declarations());

    for &route in ROUTES {
        let (base, peer) = mock_sse_sequence((0..4).map(|n| route.answer(n, false)).collect());
        let model = route.model(&base);
        let native = model.supports_incremental_tool_declarations();
        let dispatch = model.supports_mcp_tool_dispatch();
        assert_eq!(dispatch, route.chat());
        // Includes the SDK loopback route, deliberately distinct from the
        // official capability gate checked above without a network request.
        #[cfg(not(windows))]
        assert_eq!(native, matches!(route, Route::Siwc));
        #[cfg(windows)]
        assert!(!native);
        let state = Arc::new(AtomicUsize::new(0));
        let mut agent = Agent::with_tool_executor(
            model,
            FixtureCatalog(state.clone()),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(ROOT_THREAD, "catalog-fixture-writer").unwrap(),
        );
        for (n, label) in ["initial", "add", "schema change", "remove"]
            .into_iter()
            .enumerate()
        {
            state.store(n, Ordering::SeqCst);
            agent.run_turn(label).await.unwrap();
        }
        let wire = read_capture(route, peer);
        println!("{route:?} real fixture route: incremental={native} stable_dispatch={dispatch}");
        for (i, label) in [
            "add MCP target",
            "change one target schema",
            "remove target",
        ]
        .into_iter()
        .enumerate()
        {
            let before = &wire[i];
            let after = &wire[i + 1];
            assert!(
                before["tools"] == after["tools"],
                "{route:?} {label}: existing declarations are never rewritten"
            );
            assert_eq!(
                report(route, label, before, after),
                item_slots(route, before).len()
            );
        }
        let add_tail = &item_slots(route, &wire[1])[item_slots(route, &wire[0]).len()..];
        let shape_tail = &item_slots(route, &wire[2])[item_slots(route, &wire[1]).len()..];
        let remove_tail = &item_slots(route, &wire[3])[item_slots(route, &wire[2]).len()..];
        assert!(catalog_item(add_tail, NEW_TOOL));
        if native {
            assert!(add_tail.iter().any(|v| v["type"] == "additional_tools"));
            assert!(shape_tail.iter().any(
                |v| v["type"] == "additional_tools" && v.to_string().contains("changed_shape")
            ));
            assert!(catalog_item(remove_tail, "no longer available"));
        } else if dispatch {
            assert!(wire[0]["tools"].to_string().contains("call_mcp_tool"));
            assert!(!wire[0]["tools"].to_string().contains(FIRST_TOOL));
            assert!(catalog_item(add_tail, "Host MCP catalog update"));
            assert!(catalog_item(shape_tail, "changed_shape"));
            assert!(catalog_item(remove_tail, "removed"));
        } else {
            assert!(wire[0]["tools"].to_string().contains("original_shape"));
            assert!(!wire[0]["tools"].to_string().contains(NEW_TOOL));
            assert!(catalog_item(add_tail, "unavailable in this model window"));
            assert!(catalog_item(shape_tail, "unavailable in this model window"));
            assert!(!catalog_item(shape_tail, "changed_shape"));
            assert!(
                ![add_tail, shape_tail, remove_tail]
                    .iter()
                    .flat_map(|tail| tail.iter())
                    .any(|item| item["type"] == "additional_tools")
            );
        }
    }
}

#[tokio::test]
async fn prefix_baseline_openai_encoder_for_already_accepted_native_catalog() {
    // Distinguish the pure official eligibility check from the local wire
    // test: loopback is not on the native eligibility list. Feed the encoder
    // the already-admitted representation on purpose, without overriding any
    // production admission decision or supplying real OpenAI credentials.
    let mut initial = WorldStateSnapshot::default();
    initial.set_tool_catalog(&[]);
    let mut changed = initial.clone();
    changed.set_tool_catalog(&[ToolSpec::new(
        NEW_TOOL,
        "Synthetic added target",
        json!({"type":"object"}),
    )]);
    let past = vec![
        HistoryEntry::UserMessage("Fixture request.".to_owned()),
        HistoryEntry::WorldState(initial.full_update()),
    ];
    let mut next = past.clone();
    next.push(HistoryEntry::WorldState(
        changed.update_from(Some(&initial)).unwrap(),
    ));
    let [a, b] = [past, next].map(|history| {
        fixture_request(history, Vec::new()).with_incremental_tool_declarations(true)
    });
    let route = Route::OpenAiSdk;
    let (wire, _) = capture(route, vec![a, b]).await;
    let existing = item_slots(route, &wire[0]).len();
    assert_eq!(
        report(
            route,
            "pre-admitted SDK native catalog, encoder only",
            &wire[0],
            &wire[1]
        ),
        existing
    );
    let delta = &item_slots(route, &wire[1])[existing..];
    assert_eq!(delta.len(), 1);
    assert_eq!(delta[0]["type"], "additional_tools");
    assert_eq!(delta[0]["tools"][0]["name"], NEW_TOOL);
}

#[tokio::test]
async fn prefix_baseline_manual_checkpoint_intentionally_starts_a_new_input() {
    use crate::{
        Agent, AgentLimits, CompactionOutcome, JsonlThreadStore, ModelCompactor, RepositoryBinding,
        SessionIdentity, ToolRegistry, TurnCancellation,
    };
    use std::fs;
    const PRUNED: &str = "Fixture_old_input_to_replace";
    const RULE: &str = "Fixture_rule_retained_after_checkpoint";
    for &route in ROUTES {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        let log = root.path().join("compaction.jsonl");
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("AGENTS.md"), RULE).unwrap();
        let repo = RepositoryBinding::new(repo).unwrap();
        // Let the real request estimators compare replacement vs original.
        // The tiny fake usage from the cache-parser test is not a truthful
        // anchor for this deliberately large history.
        let (base, peer) = mock_sse_sequence((0..3).map(|n| route.reply(n, None)).collect());
        let model = route.model(&base);
        let mut agent = Agent::with_tool_executor(
            model,
            ToolRegistry::new(repo.clone())
                .with_project_instructions()
                .unwrap(),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(ROOT_THREAD, "checkpoint-fixture-writer").unwrap(),
        )
        .with_auto_compactor(ModelCompactor::new(route.model(&base)), 512 * 1024)
        .unwrap()
        .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
        .unwrap();
        agent
            .run_turn(&format!(
                "{PRUNED}\n{}",
                "Synthetic old context. ".repeat(512)
            ))
            .await
            .unwrap();
        let result = agent
            .run_compaction(&TurnCancellation::new())
            .await
            .expect("production compactor request");
        assert!(matches!(result, CompactionOutcome::Compacted(_)));
        agent
            .run_turn("Fresh synthetic request after checkpoint.")
            .await
            .unwrap();
        drop(agent);
        let stored = fs::read_to_string(log).unwrap();
        assert!(
            stored.contains(PRUNED),
            "checkpoint does not rewrite original durable user turn"
        );
        assert!(
            stored
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|record| record["event"]
                    .as_str()
                    .is_some_and(|s| s.ends_with("compaction_checkpoint")))
        );
        let wire = read_capture(route, peer);
        let index = usize::from(route.chat());
        for body in &wire {
            assert_eq!(item_slots(route, body)[index]["role"], "user");
            assert!(
                item_slots(route, body)[index].to_string().contains(RULE),
                "rule authority survives checkpoint"
            );
        }
        assert!(catalog_item(item_slots(route, &wire[0]), PRUNED));
        assert!(
            catalog_item(item_slots(route, &wire[1]), PRUNED),
            "summary consumes the old history"
        );
        assert!(
            !catalog_item(item_slots(route, &wire[2]), PRUNED),
            "old body is not re-sent after checkpoint"
        );
        assert!(
            wire[1]
                .get("tools")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        );
        let common = report(
            route,
            "intentional new baseline after checkpoint",
            &wire[0],
            &wire[2],
        );
        if route.chat() {
            // Chat intentionally places the accepted summary in its first
            // system message, not a rewritten user message or trailing state.
            assert_eq!(common, 0);
            assert_eq!(item_slots(route, &wire[2])[0]["role"], "system");
            assert!(
                item_slots(route, &wire[2])[0]["content"]
                    .as_str()
                    .unwrap()
                    .ends_with("Synthetic answer.")
            );
        } else {
            assert_eq!(common, index + 1);
        }
        assert!(wire[0].get("prompt_cache_key") == wire[1].get("prompt_cache_key"));
        assert!(wire[0].get("prompt_cache_key") == wire[2].get("prompt_cache_key"));
    }
}
