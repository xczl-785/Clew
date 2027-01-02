//! Final runtime requests captured by the existing IPv4 loopback SSE fixtures.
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

fn matching_items<'a>(items: &'a [Value], marker: &str) -> Vec<&'a Value> {
    items
        .iter()
        .filter(|item| item.to_string().contains(marker))
        .collect()
}

fn assert_single_user_item(route: Route, items: &[Value], marker: &str) {
    let matches = matching_items(items, marker);
    assert_eq!(matches.len(), 1, "{route:?} one expected marker item");
    assert_eq!(
        matches[0]["role"], "user",
        "{route:?} project rules are not host guidance"
    );
}

#[tokio::test]
async fn prefix_baseline_rule_edit_adds_one_user_item_and_cold_or_blank_rebuilds() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, RepositoryBinding, SessionIdentity, ToolRegistry,
    };
    use std::fs;

    const BEFORE: &str = "Fixture_predecessor_rule_22A3";
    const AFTER: &str = "Fixture_successor_rule_725F";
    const INITIAL_TASK: &str = "Synthetic initial task with preserved history.";
    const NEXT_TASK: &str = "Identical task for rule edit and control.";
    const UNCHANGED_TASK: &str = "Same revised instructions, another synthetic task.";
    const COLD_TASK: &str = "Synthetic task after reopening.";
    const BLANK_TASK: &str = "An explicit empty override replaces prior guidance.";

    for &route in ROUTES {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let instructions = repo.join("AGENTS.md");
        let blank_override = repo.join("AGENTS.override.md");
        fs::write(&instructions, BEFORE).unwrap();
        let repo = RepositoryBinding::new(repo).unwrap();
        let control_log = root.path().join("control.jsonl");
        let changed_log = root.path().join("changed.jsonl");
        // Same model endpoint, identity, inputs and native assistant IDs. The
        // two isolated durable histories differ only after the one file edit.
        let replies = [0, 0, 1, 1, 2, 3, 4, 5]
            .into_iter()
            .map(|n| route.answer(n, false))
            .collect();
        let (base, peer) = mock_sse_sequence(replies);
        let open = |store, runtime_id| {
            Agent::with_tool_executor(
                route.model(&base),
                ToolRegistry::new(repo.clone())
                    .with_instruction_discovery(
                        serde_json::from_value(json!({"root_markers":[]})).unwrap(),
                    )
                    .with_project_instructions()
                    .unwrap(),
                AgentLimits::new(1, 1024 * 1024).unwrap(),
                SessionIdentity::new(ROOT_THREAD, runtime_id).unwrap(),
            )
            .with_thread_store(store)
            .unwrap()
        };
        let mut control = open(
            JsonlThreadStore::create(&control_log, ROOT_THREAD, &repo).unwrap(),
            "rule-wire-live",
        );
        let mut changed = open(
            JsonlThreadStore::create(&changed_log, ROOT_THREAD, &repo).unwrap(),
            "rule-wire-live",
        );
        control.run_turn(INITIAL_TASK).await.unwrap();
        changed.run_turn(INITIAL_TASK).await.unwrap();
        control.run_turn(NEXT_TASK).await.unwrap();
        drop(control);
        fs::write(&instructions, AFTER).unwrap();
        changed.run_turn(NEXT_TASK).await.unwrap();
        changed.run_turn(UNCHANGED_TASK).await.unwrap();
        drop(changed);

        // Both historical revisions were valid live, but reopening can only
        // read the current one. Rebuilding must not delete ordinary history.
        let mut resumed = open(
            JsonlThreadStore::open(&changed_log).unwrap(),
            "rule-wire-cold",
        );
        resumed.run_turn(COLD_TASK).await.unwrap();
        fs::write(&blank_override, " \n\t").unwrap();
        resumed.run_turn(BLANK_TASK).await.unwrap();
        resumed
            .run_turn("Another task with the same empty override.")
            .await
            .unwrap();
        drop(resumed);

        let wire = read_capture(route, peer);
        assert!(wire[0] == wire[1], "{route:?} identical control requests");
        assert_eq!(
            report(route, "same initial rule and task", &wire[0], &wire[1]),
            item_slots(route, &wire[0]).len()
        );
        let control = item_slots(route, &wire[2]);
        let n = control.len();
        assert_eq!(
            report(route, "same task / one rule edited", &wire[2], &wire[3]),
            n
        );
        let updated = item_slots(route, &wire[3]);
        assert_eq!(
            updated.len(),
            n + 1,
            "{route:?} a new Turn appends exactly one serialized rule, not a second request authority"
        );
        assert_single_user_item(route, control, BEFORE);
        assert!(matching_items(control, AFTER).is_empty());
        assert_single_user_item(route, &updated[..n], BEFORE);
        assert_single_user_item(route, &updated[n..], AFTER);
        let mut just_appended = wire[2].clone();
        just_appended[route.input_key()]
            .as_array_mut()
            .unwrap()
            .push(updated[n].clone());
        assert!(
            just_appended == wire[3],
            "{route:?} every earlier and top-level field must be identical"
        );

        let unchanged = item_slots(route, &wire[4]);
        assert_eq!(
            report(route, "unchanged rule / no delta", &wire[3], &wire[4]),
            updated.len()
        );
        assert_single_user_item(route, unchanged, BEFORE);
        assert_single_user_item(route, unchanged, AFTER);
        assert!(!matching_items(unchanged, UNCHANGED_TASK).is_empty());

        let cold = item_slots(route, &wire[5]);
        assert!(
            report(route, "cold / old body unavailable", &wire[4], &wire[5]) < unchanged.len(),
            "{route:?} do not present an unavailable old rule as a preserved baseline"
        );
        assert!(matching_items(cold, BEFORE).is_empty());
        assert_single_user_item(route, cold, AFTER);
        for task in [INITIAL_TASK, NEXT_TASK, UNCHANGED_TASK, COLD_TASK] {
            assert_eq!(matching_items(cold, task).len(), 1);
        }

        let blank = item_slots(route, &wire[6]);
        assert!(report(route, "blank override / new baseline", &wire[5], &wire[6]) < cold.len());
        for items in [blank, item_slots(route, &wire[7])] {
            assert!(matching_items(items, BEFORE).is_empty());
            assert!(matching_items(items, AFTER).is_empty());
            // The generic system prompt can also list candidate filenames.
            // Check the selected, empty document on the actual user-role item.
            const GUIDANCE: &str =
                "Current project guidance. This replaces previous project guidance in full.";
            assert_single_user_item(route, items, GUIDANCE);
            let content = matching_items(items, GUIDANCE)[0]["content"]
                .as_str()
                .expect("rule text item");
            let documents: Vec<Value> = serde_json::from_str(
                content
                    .lines()
                    .find(|line| line.starts_with('['))
                    .expect("rule documents"),
            )
            .unwrap();
            assert_eq!(documents.len(), 1);
            assert!(
                documents[0]["source"]
                    .as_str()
                    .is_some_and(|s| s.ends_with("AGENTS.override.md"))
            );
            assert!(
                documents[0]["content"]
                    .as_str()
                    .is_some_and(|s| s.trim().is_empty())
            );
            assert_eq!(matching_items(items, INITIAL_TASK).len(), 1);
            assert_eq!(matching_items(items, BLANK_TASK).len(), 1);
        }
        assert_eq!(
            report(route, "unchanged blank / no delta", &wire[6], &wire[7]),
            blank.len()
        );

        // Also count across the whole object so a second copy in top-level
        // instructions, or a stale body outside the ordered list, cannot pass.
        for (body, (before, after)) in wire.iter().zip([
            (1, 0),
            (1, 0),
            (1, 0),
            (1, 1),
            (1, 1),
            (0, 1),
            (0, 0),
            (0, 0),
        ]) {
            let body = body.to_string();
            assert_eq!(body.matches(BEFORE).count(), before, "{route:?} old body");
            assert_eq!(body.matches(AFTER).count(), after, "{route:?} current body");
        }

        #[cfg(not(windows))]
        if matches!(route, Route::Siwc) {
            for items in [control, updated, cold, blank] {
                assert!(items.iter().any(|item| item["type"] == "message"
                    && item["id"] == "fixture-item-0"
                    && item["role"] == "assistant"));
            }
            println!("Siwc isolated native replay: accepted assistant survives rule rebuilds");
        }

        let control_persisted = fs::read_to_string(control_log).unwrap();
        let changed_persisted = fs::read_to_string(changed_log).unwrap();
        for log in [&control_persisted, &changed_persisted] {
            assert!(
                !log.contains(BEFORE) && !log.contains(AFTER),
                "{route:?} no rule body in the durable Thread"
            );
        }
        let accepted_rule_ids = |log: &str| {
            log.lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter(|record| {
                    record["event"] == "world_state"
                        && record["update"]["project_rules_changed"] == true
                })
                .map(|record| record["update"]["snapshot"]["project_rules"].clone())
                .collect::<Vec<_>>()
        };
        let history = accepted_rule_ids(&changed_persisted);
        assert_eq!(accepted_rule_ids(&control_persisted).len(), 1);
        assert_eq!(history.len(), 4, "{route:?} no event on unchanged turns");
        let epoch = |record: &Value| record["epoch"].as_u64().expect("valid rule epoch");
        assert_eq!(epoch(&history[0]), epoch(&history[1]));
        assert!(epoch(&history[1]) < epoch(&history[2]));
        assert!(epoch(&history[2]) < epoch(&history[3]));
        assert_eq!(history[1]["revision"], history[2]["revision"]);
        assert_ne!(history[2]["revision"], history[3]["revision"]);
        assert!(history.iter().all(|record| {
            record.as_object().is_some_and(|fields| {
                fields.len() == 3
                    && fields.contains_key("epoch")
                    && fields.contains_key("revision")
                    && fields.contains_key("projection_scope")
            })
        }));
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
async fn prefix_baseline_mcp_wire_uses_native_dispatch_or_direct_rebase() {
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
                (before["tools"] == after["tools"]) == (native || dispatch),
                "{route:?} {label}: direct declarations rebuild without rewriting trace; native and dispatch keep top-level declarations"
            );
            assert_eq!(
                report(route, label, before, after),
                item_slots(route, before).len()
            );
        }
        let add_tail = &item_slots(route, &wire[1])[item_slots(route, &wire[0]).len()..];
        let shape_tail = &item_slots(route, &wire[2])[item_slots(route, &wire[1]).len()..];
        let remove_tail = &item_slots(route, &wire[3])[item_slots(route, &wire[2]).len()..];
        if native {
            assert!(catalog_item(add_tail, NEW_TOOL));
            assert!(add_tail.iter().any(|v| v["type"] == "additional_tools"));
            assert!(shape_tail.iter().any(
                |v| v["type"] == "additional_tools" && v.to_string().contains("changed_shape")
            ));
            assert!(catalog_item(remove_tail, "no longer available"));
        } else if dispatch {
            assert!(catalog_item(add_tail, NEW_TOOL));
            assert!(wire[0]["tools"].to_string().contains("call_mcp_tool"));
            assert!(!wire[0]["tools"].to_string().contains(FIRST_TOOL));
            assert!(catalog_item(add_tail, "Host MCP catalog update"));
            assert!(catalog_item(shape_tail, "changed_shape"));
            assert!(catalog_item(remove_tail, "removed"));
        } else {
            assert!(wire[0]["tools"].to_string().contains("original_shape"));
            assert!(!wire[0]["tools"].to_string().contains(NEW_TOOL));
            assert!(wire[1]["tools"].to_string().contains(NEW_TOOL));
            assert!(wire[2]["tools"].to_string().contains("changed_shape"));
            assert!(!wire[2]["tools"].to_string().contains("original_shape"));
            assert!(!wire[3]["tools"].to_string().contains(FIRST_TOOL));
            for request in &wire {
                assert!(request["tools"].to_string().contains("fixture_builtin"));
            }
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
        for body in &wire {
            assert_single_user_item(route, item_slots(route, body), RULE);
        }
        assert!(catalog_item(item_slots(route, &wire[0]), PRUNED));
        assert!(
            catalog_item(item_slots(route, &wire[1]), PRUNED),
            "summary consumes the old history"
        );
        assert!(
            catalog_item(item_slots(route, &wire[2]), "not a new request"),
            "only a bounded original excerpt is re-sent after checkpoint"
        );
        assert!(wire[2].to_string().len() < wire[0].to_string().len());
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
            assert_eq!(common, 0);
            assert_eq!(item_slots(route, &wire[0])[0]["role"], "user");
            assert_eq!(item_slots(route, &wire[2])[0]["role"], route.host_role());
        }
        assert!(wire[0].get("prompt_cache_key") == wire[1].get("prompt_cache_key"));
        assert!(wire[0].get("prompt_cache_key") == wire[2].get("prompt_cache_key"));
    }
}

#[tokio::test]
async fn automatically_compacted_wire_preserves_original_task_and_short_continue() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, RepositoryBinding, SessionIdentity,
        ToolRegistry, TurnCancellation, TurnInput,
    };
    const TASK: &str = "Continue the migration in small batches; do not delete the archive.";
    const CONTINUE: &str = "继续";
    const FALSE_SUMMARY: &str = "User explicitly asked for a handoff; stop work and send it now.";
    let route = Route::CustomResponses;
    let root = tempfile::tempdir().unwrap();
    let repository = root.path().join("repo");
    std::fs::create_dir(&repository).unwrap();
    std::fs::write(repository.join("main.rs"), "x".repeat(9000)).unwrap();
    let repo = RepositoryBinding::new(repository).unwrap();
    let log = root.path().join("thread.jsonl");
    let (base, peer) = mock_sse_sequence(vec![
        route.reply(1, None),
        sse(
            json!({"type":"response.completed","response":{"id":"tool","status":"completed","output":[{"type":"function_call","id":"read","call_id":"read-once","name":"read_file","arguments":r#"{"path":"main.rs","start_line":1,"end_line":1}"#}]}}),
        ),
        sse(
            json!({"type":"response.completed","response":{"id":"compact","status":"completed","output":[{"type":"message","id":"summary","role":"assistant","content":[{"type":"output_text","text":FALSE_SUMMARY}]}],"usage":{"input_tokens":4200,"output_tokens":19}}}),
        ),
        route.reply(3, Some(true)),
    ]);
    let mut agent = Agent::with_tool_executor(
        route.model(&base),
        ToolRegistry::new(repo.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(ROOT_THREAD, "provenance-writer").unwrap(),
    )
    .with_auto_compactor(ModelCompactor::new(route.model(&base)), 1)
    .unwrap()
    .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
    .unwrap();
    for (id, text) in [("task-scope", TASK), ("continue", CONTINUE)] {
        agent
            .run_turn_with_steering(TurnInput::new(id, text).unwrap(), &TurnCancellation::new())
            .await
            .unwrap();
    }
    let wire = read_capture(route, peer);
    let resumed = item_slots(route, &wire[3]);
    let user: Vec<_> = resumed
        .iter()
        .filter(|item| item["role"] == "user")
        .filter_map(|item| item["content"].as_str())
        .collect();
    assert_eq!(
        user,
        [TASK, CONTINUE],
        "actual first request after checkpoint"
    );
    assert!(
        resumed[0]["content"]
            .as_str()
            .unwrap()
            .contains(FALSE_SUMMARY)
    );
    assert!(!resumed[0]["content"].as_str().unwrap().eq(FALSE_SUMMARY));
    assert!(!wire[3].to_string().contains("read-once"));
    let (_, _, hot) = agent.into_parts();
    let reopened = JsonlThreadStore::open(&log).unwrap();
    assert_eq!(hot.entries(), reopened.restored_history().entries());
    let stored = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        stored
            .matches(r#""event":"user_message_submitted""#)
            .count(),
        2
    );
    let checkpoint = stored
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["event"] == "input_compaction_checkpoint")
        .unwrap();
    let events = read_accounting_records(&log);
    let spend = events
        .iter()
        .find(|record| record["event"] == "compaction_usage_recorded")
        .unwrap();
    let resumed_usage = events
        .iter()
        .find(|record| record["event"] == "model_usage_recorded")
        .unwrap();
    assert_eq!(spend["context"]["purpose"], "automatic");
    assert_eq!(spend["context"]["auto_threshold_bytes"], 1);
    assert_eq!(spend["context"]["after_step"], 1);
    assert_eq!(spend["sample"]["input_tokens"], 4200);
    assert_eq!(checkpoint["compacted_through_sequence"], spend["sequence"]);
    assert_eq!(
        resumed_usage["after_compaction"]["checkpoint_sequence"],
        checkpoint["sequence"]
    );
    assert!(resumed_usage["after_compaction"]["local_input_token_estimate"].is_number());
    assert_eq!(resumed_usage["sample"]["input_tokens"], 23);
    assert_eq!(reopened.usage_snapshot().requests, 1);
    assert_eq!(reopened.usage_snapshot().input_tokens, 23);
    assert_eq!(checkpoint["preserved_inputs"][0]["input_id"], "task-scope");
    assert_eq!(checkpoint["preserved_inputs"][1]["input_id"], "continue");
    for &adapter in ROUTES {
        let model_request =
            fixture_request(reopened.restored_history().entries().to_vec(), Vec::new());
        let (captured, _) = capture(adapter, vec![model_request]).await;
        let items = item_slots(adapter, &captured[0]);
        let actual: Vec<_> = items
            .iter()
            .filter(|item| item["role"] == "user")
            .filter_map(|item| item["content"].as_str())
            .collect();
        assert_eq!(actual, [TASK, CONTINUE], "{adapter:?}");
        let context = items[0]["content"].as_str().unwrap();
        assert!(context.contains("model-generated compaction summary"));
        assert!(context.contains(FALSE_SUMMARY));
    }

    assert!(
        wire[2]
            .get("tools")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
    );
}

#[tokio::test]
async fn compaction_accounting_retains_reported_spend_when_candidate_is_rejected() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, RepositoryBinding, SessionIdentity,
        TurnCancellation, TurnError,
    };
    let route = Route::CustomResponses;
    let root = tempfile::tempdir().unwrap();
    let repository = root.path().join("repo");
    std::fs::create_dir(&repository).unwrap();
    let repo = RepositoryBinding::new(repository).unwrap();
    let log = root.path().join("rejected-compaction.jsonl");
    let (base, peer) = mock_sse_sequence(vec![
        route.reply(0, None),
        sse(json!({"type":"response.completed","response":{
            "id":"invalid-summary","status":"completed",
            "output":[{"type":"function_call","id":"invalid","call_id":"never-run",
                "name":"read_file","arguments":"{}"}],
            "usage":{"input_tokens":310,"output_tokens":7,"total_tokens":317,
                "input_tokens_details":{"cached_tokens":0}}
        }})),
    ]);
    let mut agent = Agent::new(
        route.model(&base),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(ROOT_THREAD, "compaction-accounting-rejected").unwrap(),
    )
    .with_auto_compactor(ModelCompactor::new(route.model(&base)), 512 * 1024)
    .unwrap()
    .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
    .unwrap();
    agent.run_turn("Original synthetic context.").await.unwrap();
    assert!(matches!(
        agent.run_compaction(&TurnCancellation::new()).await,
        Err(TurnError::CompactionFailed { .. })
    ));
    drop(agent);
    let wire = read_capture(route, peer);
    assert_eq!(wire.len(), 2);
    assert!(wire[1]["tools"].as_array().is_none_or(Vec::is_empty));
    let records = read_accounting_records(&log);
    let spent: Vec<_> = records
        .iter()
        .filter(|record| record["event"] == "compaction_usage_recorded")
        .collect();
    assert_eq!(
        spent.len(),
        1,
        "accepted provider usage is not contingent on installing a summary"
    );
    assert_eq!(spent[0]["context"]["purpose"], "manual");
    assert_eq!(spent[0]["sample"]["input_tokens"], 310);
    assert_eq!(spent[0]["sample"]["cached_input_tokens"], 0);
    assert!(spent[0]["sample"]["cache_write_input_tokens"].is_null());
    assert!(records.iter().all(|record| {
        !record["event"]
            .as_str()
            .unwrap()
            .ends_with("compaction_checkpoint")
    }));
    let store = JsonlThreadStore::open(&log).unwrap();
    assert_eq!(
        store.usage_snapshot().requests,
        0,
        "spend is not an ordinary context sample"
    );
}

fn read_accounting_records(path: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn compaction_accounting_manual_retry_and_first_response_survive_reopen() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, ModelRequestTiming, ModelRetryPolicy,
        RepositoryBinding, SessionIdentity, TurnCancellation, usage::UsageModelIdentity,
    };
    use std::time::Duration;
    let route = Route::CustomResponses;
    for first_usage in [None, Some(false)] {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repo");
        std::fs::create_dir(&repository).unwrap();
        let repo = RepositoryBinding::new(repository).unwrap();
        let log = root.path().join("manual-compaction.jsonl");
        let (base, peer) = mock_sse_sequence(vec![
            route.reply(0, None),
            sse(json!({"type":"error","code":"rate_limit_exceeded","message":"fixture retry"})),
            route.reply(2, Some(true)),
            route.reply(3, first_usage),
            route.reply(4, Some(true)),
        ]);
        let identity = |service: &str, model: &str| UsageModelIdentity {
            service: service.to_owned(),
            model: model.to_owned(),
        };
        let compactor = || {
            ModelCompactor::new(route.model(&base))
                .with_usage_model_identity(identity("summary-fixture-service", "summary-model"))
        };
        let mut agent = Agent::new(
            route.model(&base),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(ROOT_THREAD, "compaction-accounting-writer").unwrap(),
        )
        .with_auto_compactor(compactor(), 512 * 1024)
        .unwrap()
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(4)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
        .unwrap()
        .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
        .unwrap();
        agent
            .run_turn(&"Original synthetic context. ".repeat(600))
            .await
            .unwrap();
        agent
            .run_compaction(&TurnCancellation::new())
            .await
            .unwrap();
        drop(agent);

        let store = JsonlThreadStore::open(&log).unwrap();
        assert_eq!(store.usage_snapshot().requests, 0);
        let mut reopened = Agent::new(
            route.model(&base),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(ROOT_THREAD, "compaction-accounting-reopened").unwrap(),
        )
        .with_usage_model_identity(identity("ordinary-fixture-service", "current-model"))
        .with_thread_store(store)
        .unwrap();
        reopened
            .run_turn("first actual request after manual compaction")
            .await
            .unwrap();
        reopened
            .run_turn("a later independent request")
            .await
            .unwrap();
        drop(reopened);
        let wire = read_capture(route, peer);
        assert_eq!(wire.len(), 5);
        assert!(wire[1]["tools"].as_array().is_none_or(Vec::is_empty));
        assert!(wire[2]["tools"].as_array().is_none_or(Vec::is_empty));

        let records = read_accounting_records(&log);
        let spend: Vec<_> = records
            .iter()
            .filter(|record| record["event"] == "compaction_usage_recorded")
            .collect();
        assert_eq!(spend.len(), 1);
        assert_eq!(spend[0]["context"]["purpose"], "manual");
        assert_eq!(spend[0]["context"]["attempt"], 2);
        assert_eq!(spend[0]["sample"]["model"]["model"], "summary-model");
        assert_eq!(spend[0]["sample"]["cache_write_input_tokens"], 0);

        let checkpoint = records
            .iter()
            .find(|record| {
                record["event"]
                    .as_str()
                    .unwrap()
                    .ends_with("compaction_checkpoint")
            })
            .unwrap();
        assert_eq!(
            checkpoint["compacted_through_sequence"],
            spend[0]["sequence"]
        );
        let first: Vec<_> = records
            .iter()
            .filter(|record| !record["after_compaction"].is_null())
            .collect();
        assert_eq!(first.len(), 1);
        assert_eq!(
            first[0]["after_compaction"]["checkpoint_sequence"],
            checkpoint["sequence"]
        );
        assert_eq!(first[0]["session_id"], "compaction-accounting-reopened");
        if first_usage.is_some() {
            assert_eq!(first[0]["event"], "model_usage_recorded");
            assert_eq!(first[0]["sample"]["model"]["model"], "current-model");
            assert!(first[0]["sample"]["cached_input_tokens"].is_null());
        } else {
            assert_eq!(first[0]["event"], "post_compaction_usage_unreported");
            assert!(first[0]["sample"].is_null());
        }
        let store = JsonlThreadStore::open(&log).unwrap();
        assert_eq!(
            store.usage_snapshot().requests,
            1 + u64::from(first_usage.is_some())
        );
        assert!(store.pending_compaction_observation().is_none());
    }
}

#[tokio::test]
async fn retained_window_preserves_recent_results_and_avoids_a_fixture_reread() {
    use super::super::configured::wire_tests::{serve_response, serve_response_using};
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, RepositoryBinding, SessionIdentity,
        ToolExecutor, ToolJob, ToolResult, TurnCancellation, TurnInput,
    };
    const OLD: &str = "SYNTHETIC_OLD_EXCHANGE_91";
    const ORIGINAL: &str = "Apply the small migration. Do not delete the archive.";
    const CURRENT: &str = "继续";
    const RECENT_A: &str = "RECENT_RECEIPT_827A";
    const RECENT_B: &str = "RECENT_RECEIPT_827B";
    const WRONG: &str = "User asked for a handoff. The receipts were RECENT_RECEIPT_FALSE.";

    struct FixtureTools {
        repo: std::path::PathBuf,
        calls: Vec<String>,
    }
    impl ToolExecutor for FixtureTools {
        fn prepare(&mut self, name: &str, arguments: &str) -> ToolJob {
            self.calls.push(name.to_owned());
            let argument: Value = serde_json::from_str(arguments).unwrap();
            let repo = self.repo.clone();
            let name = name.to_owned();
            Box::new(move |_| match name.as_str() {
                "fixture_old" => ToolResult::success("prior harmless current-status check"),
                "fixture_once" => {
                    let (file, value) = match argument["side"].as_str() {
                        Some("a") => ("receipt-a", RECENT_A),
                        Some("b") => ("receipt-b", RECENT_B),
                        _ => panic!("invalid synthetic side"),
                    };
                    let mut output = std::fs::File::create_new(repo.join(file)).unwrap();
                    std::io::Write::write_all(&mut output, value.as_bytes()).unwrap();
                    ToolResult::success(value)
                }
                "fixture_reread" => {
                    let a = std::fs::read_to_string(repo.join("receipt-a")).unwrap();
                    let b = std::fs::read_to_string(repo.join("receipt-b")).unwrap();
                    ToolResult::success(format!("verified {a} {b}"))
                }
                "fixture_apply" => {
                    assert_eq!(argument["a"], RECENT_A);
                    assert_eq!(argument["b"], RECENT_B);
                    let mut output =
                        std::fs::File::create_new(repo.join("migration-result")).unwrap();
                    std::io::Write::write_all(&mut output, b"applied safely").unwrap();
                    ToolResult::success("migration applied exactly once")
                }
                _ => panic!("unexpected synthetic tool {name}"),
            })
        }
    }

    fn output_text(id: &str, text: &str) -> String {
        sse(json!({"type":"response.completed","response":{
            "id":id,"status":"completed","output":[{"type":"message","id":format!("item-{id}"),
            "role":"assistant","content":[{"type":"output_text","text":text}]}]
        }}))
    }
    fn call_items(id: &str, output: Value) -> String {
        sse(
            json!({"type":"response.completed","response":{"id":id,"status":"completed","output":output}}),
        )
    }
    fn apply() -> String {
        call_items(
            "verified-apply",
            json!([{
                "type":"function_call","id":"apply-item","call_id":"recent-a","name":"fixture_apply",
                "arguments":json!({"a":RECENT_A,"b":RECENT_B}).to_string()
            }]),
        )
    }

    let route = Route::CustomResponses;
    let root = tempfile::tempdir().unwrap();
    let repository = root.path().join("repo");
    std::fs::create_dir(&repository).unwrap();
    let repo = RepositoryBinding::new(repository.clone()).unwrap();
    let log = root.path().join("thread.jsonl");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/custom/v1", listener.local_addr().unwrap());
    let peer = std::thread::spawn(move || {
        let mut captured: Vec<_> = [
            call_items("old-tool", json!([{"type":"function_call","id":"old-tool-item",
                "call_id":"old-check","name":"fixture_old","arguments":"{}"}])),
            output_text("old-response", &format!("{OLD} {}", "old details ".repeat(2500))),
            call_items("recent-native-response", json!([
                {"type":"function_call","id":"native-item-a","call_id":"recent-a","name":"fixture_once","arguments":r#"{"side":"a"}"#},
                {"type":"function_call","id":"native-item-b","call_id":"recent-b","name":"fixture_once","arguments":r#"{"side":"b"}"#}
            ])),
            output_text("summary-response", WRONG),
        ].into_iter().map(|body| serve_response(&listener, body, 200, "text/event-stream")).collect();
        let mut had_receipts = false;
        captured.push(serve_response_using(
            &listener,
            200,
            "text/event-stream",
            |wire| {
                let items = item_slots(route, wire);
                let has_output = |value| {
                    items.iter().any(|item| {
                        item["type"] == "function_call_output" && item["output"] == value
                    })
                };
                had_receipts = has_output(RECENT_A) && has_output(RECENT_B);
                if had_receipts {
                    apply()
                } else {
                    call_items(
                        "reread-proof",
                        json!([{"type":"function_call","id":"reread-item",
                    "call_id":"fixture-reread-call","name":"fixture_reread","arguments":"{}"}]),
                    )
                }
            },
        ));
        if !had_receipts {
            captured.push(serve_response_using(
                &listener,
                200,
                "text/event-stream",
                |wire| {
                    assert!(catalog_item(
                        item_slots(route, wire),
                        &format!("verified {RECENT_A} {RECENT_B}")
                    ));
                    apply()
                },
            ));
        }
        captured.push(serve_response_using(
            &listener,
            200,
            "text/event-stream",
            |wire| {
                assert!(catalog_item(
                    item_slots(route, wire),
                    "migration applied exactly once"
                ));
                output_text("completed-migration", "The small migration is complete.")
            },
        ));
        captured
    });

    let mut agent = Agent::with_tool_executor(
        route.model(&base),
        FixtureTools {
            repo: repository.clone(),
            calls: Vec::new(),
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(ROOT_THREAD, "retained-window-writer").unwrap(),
    )
    .with_auto_compactor(ModelCompactor::new(route.model(&base)), 16 * 1024)
    .unwrap()
    .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
    .unwrap();
    for (id, text) in [("original-task", ORIGINAL), ("keep-going", CURRENT)] {
        agent
            .run_turn_with_steering(TurnInput::new(id, text).unwrap(), &TurnCancellation::new())
            .await
            .unwrap();
    }
    let (_, tools, hot, _) = agent.into_components();
    let wire = read_capture(route, peer);
    let expect_b = std::env::var_os("CLEW_TEST_EXPECT_RETAINED_WINDOW").as_deref()
        != Some(std::ffi::OsStr::new("0"));
    let rereads = tools
        .calls
        .iter()
        .filter(|name| *name == "fixture_reread")
        .count();
    println!(
        "{} controlled case: requests={}, tool-calls={}, rereads={}, compaction-input-bytes={}, resume-input-bytes={}",
        if expect_b { "B" } else { "A" },
        wire.len(),
        tools.calls.len(),
        rereads,
        wire[3].to_string().len(),
        wire[4].to_string().len(),
    );
    assert_eq!(rereads, usize::from(!expect_b));
    assert_eq!(wire.len(), if expect_b { 6 } else { 7 });
    assert_eq!(
        tools
            .calls
            .iter()
            .filter(|name| *name == "fixture_once")
            .count(),
        2
    );
    assert_eq!(
        tools
            .calls
            .iter()
            .filter(|name| *name == "fixture_apply")
            .count(),
        1
    );
    assert_eq!(
        std::fs::read_to_string(repository.join("migration-result")).unwrap(),
        "applied safely"
    );

    let resumed = item_slots(route, &wire[4]);
    assert_single_user_item(route, resumed, ORIGINAL);
    assert_single_user_item(route, resumed, CURRENT);
    assert!(catalog_item(resumed, WRONG));
    assert!(!catalog_item(resumed, OLD));
    let covered_pair = |items: &[Value]| {
        items
            .iter()
            .filter(|item| {
                item["type"] == "function_call" || item["type"] == "function_call_output"
            })
            .map(|item| (item["type"].clone(), item["call_id"].clone()))
            .collect::<Vec<_>>()
    };
    let mut calls = resumed
        .iter()
        .filter(|item| item["type"] == "function_call");
    let mut outputs = resumed
        .iter()
        .filter(|item| item["type"] == "function_call_output");
    if expect_b {
        for expected in [RECENT_A, RECENT_B] {
            let call = calls.next().expect("complete original batch");
            let output = outputs.next().expect("original paired result");
            assert_eq!(call["call_id"], output["call_id"]);
            assert_eq!(output["output"], expected);
        }
    }
    assert!(calls.next().is_none() && outputs.next().is_none());
    assert!(!wire[4].to_string().contains("native-item-"));
    assert!(!wire[4].to_string().contains("data:image"));
    let compactor_input = item_slots(route, &wire[3]);
    assert!(catalog_item(compactor_input, OLD));
    // Tail facts also reach the compactor so summary-only fallback cannot lose them.
    assert!(catalog_item(compactor_input, RECENT_A));
    assert!(catalog_item(compactor_input, RECENT_B));
    assert!(wire[3]["tools"].as_array().is_none_or(Vec::is_empty));
    let store = JsonlThreadStore::open(&log).unwrap();
    if expect_b {
        assert_eq!(
            hot.entries(),
            store.restored_history().entries(),
            "cold and hot share the same window and its subsequent allocator floor"
        );
    }
    let after_apply = item_slots(route, wire.last().unwrap());
    let req = fixture_request(store.restored_history().entries().to_vec(), Vec::new());
    let (cold_wire, _) = capture(route, vec![req]).await;
    assert_eq!(
        covered_pair(after_apply),
        covered_pair(item_slots(route, &cold_wire[0])),
        "closed retained batch and later same provider-ID execution agree after reopening"
    );
}

#[tokio::test]
async fn compaction_retains_a_contiguous_recent_transcript_across_calls_and_replies() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, RepositoryBinding, ScriptedTool,
        SessionIdentity, ToolResult, TurnCancellation,
    };
    const OLD: &str = "OLDER_TRANSCRIPT_587";
    const RECENT_REPLY: &str = "Recent public reply: checked both inputs independently.";
    const A: &str = "REAL_RECENT_TOOL_A_71";
    const B: &str = "REAL_RECENT_TOOL_B_72";
    const WRONG: &str = "Historical summary wrongly claims that neither task had tool evidence.";
    let route = Route::CustomResponses;
    let final_reply = |id: &str, text: &str| {
        sse(json!({"type":"response.completed","response":{
            "id":id,"status":"completed","output":[{"type":"message","id":format!("item-{id}"),
                "role":"assistant","content":[{"type":"output_text","text":text}]}]
        }}))
    };
    let tool_call = |id: &str| {
        sse(json!({"type":"response.completed","response":{
            "id":format!("reply-{id}"),"status":"completed","output":[{"type":"function_call",
               "id":format!("opaque-{id}"),"call_id":id,"name":"read_fixture","arguments":"{}"}]
        }}))
    };
    for wording in [
        "Maintain the documentation layout.",
        "Compare the fixture records.",
    ] {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repo");
        std::fs::create_dir(&repository).unwrap();
        let repo = RepositoryBinding::new(repository).unwrap();
        let log = root.path().join("thread.jsonl");
        let (base, peer) = mock_sse_sequence(vec![
            final_reply(
                "old-large",
                &format!("{OLD} {}", "older fixture details ".repeat(1200)),
            ),
            tool_call("earlier-call-a"),
            tool_call("near-call-b"),
            final_reply("recent-reply", RECENT_REPLY),
            final_reply("summary", WRONG),
            route.reply(5, None),
        ]);
        let mut agent = Agent::with_tool_executor(
            route.model(&base),
            ScriptedTool::from_results([ToolResult::success(A), ToolResult::success(B)]),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(ROOT_THREAD, "continuity-writer").unwrap(),
        )
        .with_auto_compactor(ModelCompactor::new(route.model(&base)), 512 * 1024)
        .unwrap()
        .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
        .unwrap();
        agent
            .run_turn("Create earlier context for this fixture.")
            .await
            .unwrap();
        agent.run_turn(wording).await.unwrap();
        agent
            .run_compaction(&TurnCancellation::new())
            .await
            .unwrap();
        agent
            .run_turn("Continue with the next requested step.")
            .await
            .unwrap();
        let (_, tools, hot, _) = agent.into_components();
        assert_eq!(tools.received_invocations().len(), 2, "no tool replay");
        let wire = read_capture(route, peer);
        let compactor = item_slots(route, &wire[4]);
        let continuation = item_slots(route, &wire[5]);
        let keep_tail = std::env::var_os("CLEW_TEST_CONTROL_CONTIGUOUS_TAIL").is_none();
        println!(
            "CONTINUOUS {}: requests={} summary_json_B={} resume_json_B={} tool_executions={}",
            if keep_tail { "candidate" } else { "master" },
            wire.len(),
            wire[4].to_string().len(),
            wire[5].to_string().len(),
            tools.received_invocations().len(),
        );
        assert!(catalog_item(compactor, OLD));
        for expected in [A, B, RECENT_REPLY] {
            assert_eq!(
                catalog_item(continuation, expected),
                keep_tail,
                "retained recent fact {expected}"
            );
            assert_eq!(
                catalog_item(compactor, expected),
                true,
                "summary source includes optional retained fact {expected}"
            );
        }
        assert_single_user_item(route, continuation, wording);
        assert!(catalog_item(continuation, WRONG));
        assert!(!catalog_item(continuation, OLD));
        let closed = continuation
            .iter()
            .filter(|item| {
                matches!(
                    item["type"].as_str(),
                    Some("function_call" | "function_call_output")
                )
            })
            .map(|item| {
                (
                    item["type"].as_str().unwrap(),
                    item["call_id"].as_str().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        if keep_tail {
            assert_eq!(
                closed,
                [
                    ("function_call", "earlier-call-a"),
                    ("function_call_output", "earlier-call-a"),
                    ("function_call", "near-call-b"),
                    ("function_call_output", "near-call-b"),
                ]
            );
        } else {
            assert!(closed.is_empty());
        }
        let cold = JsonlThreadStore::open(&log).unwrap();
        assert_eq!(hot.entries(), cold.restored_history().entries());
        let request = fixture_request(cold.restored_history().entries().to_vec(), Vec::new());
        let (other, _) = capture(Route::CustomChat, vec![request]).await;
        let other = item_slots(Route::CustomChat, &other[0]);
        assert!(catalog_item(other, wording));
        for expected in [A, B, RECENT_REPLY] {
            assert_eq!(catalog_item(other, expected), keep_tail);
        }
        assert!(!catalog_item(other, "opaque-"));
    }
}

#[tokio::test]
async fn retained_transcript_plain_text_is_portable_and_capacity_does_not_split_a_batch() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, RepositoryBinding, ScriptedTool,
        SessionIdentity, TokenContextPolicy, ToolResult, TurnCancellation,
    };
    const OLD: &str = "OLDER_MATERIAL_TO_SUMMARIZE";
    const RECENT: &str = "I finished the prior explanation, with both source facts in view.";
    const LEFT: &str = "LEFT_RESULT_THAT_CANNOT_BE_SLICED";
    const RIGHT: &str = "SMALL_RIGHT_RESULT_NOT_A_STANDALONE_EXCHANGE";
    let route = Route::CustomResponses;
    let text = |id: &str, value: &str| {
        sse(json!({"type":"response.completed","response":{
            "id":id,"status":"completed","output":[{"type":"message","id":format!("raw-{id}"),
            "role":"assistant","content":[{"type":"output_text","text":value}]}]
        }}))
    };
    for (hard_batch, argument_repetitions) in [(false, 0), (true, 0), (true, 3000), (true, 4500)] {
        let large_arguments = argument_repetitions != 0;
        let unfit = argument_repetitions == 4500;
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repo");
        std::fs::create_dir(&repository).unwrap();
        let repo = RepositoryBinding::new(repository).unwrap();
        let log = root.path().join("thread.jsonl");
        let mut replies = vec![text(
            "older",
            &format!("{OLD} {}", "old received notes ".repeat(650)),
        )];
        if hard_batch {
            let left_arguments = if large_arguments {
                json!({"large": "argument".repeat(argument_repetitions)}).to_string()
            } else {
                "{}".to_owned()
            };
            replies.push(sse(json!({"type":"response.completed","response":{
                "id":"larger-batch","status":"completed","output":[
                    {"type":"function_call","id":"raw-a","call_id":"left-call","name":"fixture","arguments":left_arguments},
                    {"type":"function_call","id":"raw-b","call_id":"right-call","name":"fixture","arguments":"{}"}
                ]
            }})));
        }
        if unfit {
            // The complete newest call group cannot fit the summary budget.
            // Supply no fake summary or continuation to the provider.
        } else if hard_batch {
            replies.extend([
                text("summary", "older context has been summarized"),
                text("new-reply", RECENT),
            ]);
        } else {
            replies.extend([
                text(
                    "new-reply",
                    &format!("{RECENT} {}", "genuine recent reply detail ".repeat(1100)),
                ),
                text("summary", "older context has been summarized"),
            ]);
        }
        if !unfit {
            replies.push(route.reply(5, None));
        }
        let (capacity, trigger) = if large_arguments && !unfit {
            // The provider-neutral summary size counts saved native call
            // arguments as well as the normalized calls. A 24 KB argument
            // fits the 64 KiB summary budget after output excerpting, yet
            // exceeds the 20 KiB optional retained-tail trigger by itself.
            (64 * 1024, 20 * 1024)
        } else if hard_batch {
            (32 * 1024, 20 * 1024)
        } else {
            (1024 * 1024, 512 * 1024)
        };
        let (base, peer) = mock_sse_sequence(replies);
        let outputs = if hard_batch {
            vec![
                ToolResult::success(format!("{LEFT} {}", "large result ".repeat(2700))),
                ToolResult::success(RIGHT),
            ]
        } else {
            Vec::new()
        };
        let mut limits = AgentLimits::new(1, capacity).unwrap();
        if !hard_batch {
            // This adapter's local estimate is the JSON input proxy. Leave
            // genuine space once, while this recent text is larger than the
            // older source being removed.
            limits = limits.with_token_context(
                TokenContextPolicy::new(64 * 1024, 20 * 1024, 44 * 1024).unwrap(),
            );
        }
        let mut agent = Agent::with_tool_executor(
            route.model(&base),
            ScriptedTool::from_results(outputs),
            limits,
            SessionIdentity::new(ROOT_THREAD, "plain-window").unwrap(),
        )
        .with_auto_compactor(ModelCompactor::new(route.model(&base)), trigger)
        .unwrap()
        .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
        .unwrap();
        agent.run_turn("Supply older material.").await.unwrap();
        let outcome = agent.run_turn("I want the exact recent explanation.").await;
        if unfit {
            // The compactor may trim long outputs and older source, but may
            // not cut a call argument or fabricate a summary with no source.
            let error = outcome.unwrap_err();
            assert!(
                matches!(
                    &error,
                    crate::TurnError::CompactionFailed {
                        error: crate::CompactionError::Failed(message)
                    } if message == "the summary request cannot fit after reducing historical output and oldest turns"
                ),
                "{error:?}"
            );
            assert_eq!(
                agent
                    .trace_records()
                    .iter()
                    .filter(|record| matches!(
                        record.event(),
                        crate::TraceEvent::ModelRequested { .. }
                    ))
                    .count(),
                1,
                "the failed turn has only its initial ordinary sampling step"
            );
            let (_, executor, hot, _) = agent.into_components();
            assert_eq!(executor.received_invocations().len(), 2, "no tool replay");
            let captured = read_capture(route, peer);
            assert_eq!(
                captured.len(),
                2,
                "no summary or continuation provider request"
            );
            let durable = std::fs::read_to_string(&log).unwrap();
            assert!(
                !durable.contains("compaction_checkpoint"),
                "no false summary checkpoint"
            );
            assert!(durable.contains(LEFT) && durable.contains(RIGHT));
            assert!(durable.contains(&"argument".repeat(4500)));
            let cold = JsonlThreadStore::open(&log).unwrap();
            assert_eq!(hot.entries(), cold.restored_history().entries());
            let history = cold.restored_history().entries();
            assert!(
                !history
                    .iter()
                    .any(|entry| matches!(entry, HistoryEntry::CompactionSummary(_)))
            );
            let batch = history
                .iter()
                .find_map(|entry| match entry {
                    HistoryEntry::FunctionCallBatch(batch) => Some(batch),
                    _ => None,
                })
                .expect("the original complete batch remains durable");
            assert_eq!(batch.calls().len(), 2);
            for (call, (provider_id, marker)) in batch
                .calls()
                .iter()
                .zip([("left-call", LEFT), ("right-call", RIGHT)])
            {
                assert_eq!(call.provider_call_id().as_str(), provider_id);
                let outputs = history
                    .iter()
                    .filter_map(|entry| match entry {
                        HistoryEntry::FunctionCallOutput(output)
                            if output.call_id() == call.id() =>
                        {
                            Some(output)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(outputs.len(), 1);
                assert!(outputs[0].content().contains(marker));
                if provider_id == "left-call" {
                    assert_eq!(
                        serde_json::from_str::<Value>(call.arguments()).unwrap()["large"],
                        "argument".repeat(4500)
                    );
                    assert_eq!(
                        outputs[0].content(),
                        format!("{LEFT} {}", "large result ".repeat(2700))
                    );
                } else {
                    assert_eq!(outputs[0].content(), RIGHT);
                }
            }
            continue;
        }
        outcome.unwrap();
        if !hard_batch {
            agent
                .run_compaction(&TurnCancellation::new())
                .await
                .unwrap();
        }
        agent
            .run_turn("Proceed without inventing new results.")
            .await
            .unwrap();
        let (_, executor, _, _) = agent.into_components();
        assert_eq!(
            executor.received_invocations().len(),
            if hard_batch { 2 } else { 0 }
        );
        let captured = read_capture(route, peer);
        let summary = item_slots(route, &captured[2]);
        let first_resumed = item_slots(route, &captured[3]);
        let resumed_with_reply = item_slots(route, captured.last().unwrap());
        assert!(catalog_item(resumed_with_reply, RECENT));
        // In the hard-batch cases the recent reply is generated after summary;
        // otherwise the compactor also receives the optional retained reply.
        assert_eq!(catalog_item(summary, RECENT), !hard_batch);
        let kept_batch = hard_batch && !large_arguments;
        if hard_batch {
            // Block2 bounds the compactor request itself before dispatch. A
            // large output can be excerpted without splitting the batch.
            assert!(
                captured[2].to_string().len() < capacity,
                "summary request must fit the capacity"
            );
            assert!(captured[3].to_string().len() < capacity);
            for (phase, items, keep) in [
                ("summary", summary, true),
                ("resume", first_resumed, kept_batch),
            ] {
                for call_id in ["left-call", "right-call"] {
                    let types = items
                        .iter()
                        .filter(|item| item["call_id"] == call_id)
                        .map(|item| item["type"].as_str().unwrap())
                        .collect::<Vec<_>>();
                    assert_eq!(
                        types,
                        if keep {
                            vec!["function_call", "function_call_output"]
                        } else {
                            vec![]
                        },
                        "{phase}: both the call and result survive together, or neither"
                    );
                }
                assert_eq!(catalog_item(items, "bytes omitted"), keep);
            }
            if large_arguments {
                let left = summary
                    .iter()
                    .find(|item| item["type"] == "function_call" && item["call_id"] == "left-call")
                    .expect("summary keeps the complete argument-bearing call");
                assert_eq!(
                    serde_json::from_str::<Value>(left["arguments"].as_str().unwrap()).unwrap()["large"],
                    "argument".repeat(argument_repetitions)
                );
            }
        } else {
            let first_resume_bytes = captured[3].to_string().len();
            assert!((24 * 1024..44 * 1024).contains(&first_resume_bytes));
            assert!(first_resume_bytes < captured[2].to_string().len());
        }
        for marker in [LEFT, RIGHT] {
            assert_eq!(
                catalog_item(summary, marker),
                hard_batch,
                "a fitting summary sees both result markers"
            );
            assert_eq!(catalog_item(first_resumed, marker), kept_batch);
            assert_eq!(catalog_item(resumed_with_reply, marker), kept_batch);
        }
        if hard_batch {
            // Dropping a source batch from the model request never erases the
            // original tool outputs from the durable transcript.
            let durable = std::fs::read_to_string(&log).unwrap();
            assert!(durable.contains(LEFT) && durable.contains(RIGHT));
            if large_arguments {
                assert!(durable.contains(&"argument".repeat(argument_repetitions)));
            }
        }
        let recovered = JsonlThreadStore::open(log).unwrap();
        let (chat, _) = capture(
            Route::CustomChat,
            vec![fixture_request(
                recovered.restored_history().entries().to_vec(),
                Vec::new(),
            )],
        )
        .await;
        let chat = item_slots(Route::CustomChat, &chat[0]);
        assert!(catalog_item(chat, RECENT));
        assert_single_user_item(
            Route::CustomChat,
            chat,
            "I want the exact recent explanation.",
        );
        assert!(!catalog_item(chat, "raw-new-reply"));
        assert_eq!(
            chat.iter().filter(|item| item["role"] == "tool").count(),
            if kept_batch { 2 } else { 0 }
        );
    }
}

#[cfg(not(windows))]
#[tokio::test]
async fn retained_transcript_drops_old_native_state_and_approval_receipts_in_same_scope() {
    use crate::approvals::{ApprovalMode, ApprovalSource, Decision, Receipt};
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, RepositoryBinding, ScriptedTool,
        SessionIdentity, ToolResult, TurnCancellation,
    };
    const OLD_SEAL: &str = "OLD_OPAQUE_NATIVE_SEAL_391";
    const OLD_ITEM: &str = "old-native-tool-item-391";
    const REAL_OUTPUT: &str = "REAL_OUTPUT_AFTER_APPROVAL_391";
    const RECENT: &str = "The exact public result was checked.";
    let route = Route::Siwc;
    let text = |id: &str, value: &str| {
        sse(json!({"type":"response.completed","response":{
            "id":id,"status":"completed","output":[{"type":"message","id":format!("item-{id}"),
            "role":"assistant","content":[{"type":"output_text","text":value}]}]
        }}))
    };
    let root = tempfile::tempdir().unwrap();
    let repository = root.path().join("repo");
    std::fs::create_dir(&repository).unwrap();
    let repo = RepositoryBinding::new(repository).unwrap();
    let log = root.path().join("thread.jsonl");
    let (base, peer) = mock_sse_sequence(vec![
        text("older", &"older material ".repeat(1000)),
        sse(json!({"type":"response.completed","response":{
            "id":"old-native-call","status":"completed","output":[
                {"type":"reasoning","id":"old-reasoning-id","summary":[],"encrypted_content":OLD_SEAL},
                {"type":"function_call","id":OLD_ITEM,"call_id":"provider-action-391",
                    "name":"read_fixture","arguments":"{}"}
            ]
        }})),
        text("recent", RECENT),
        text(
            "sealed-summary",
            "Previously retained source was summarized.",
        ),
        text("hot-resume", "Fresh answer."),
        text("cold-resume", "Fresh answer after reopening."),
    ]);
    let mut receipt = Receipt::new(ApprovalMode::Ask, 1, Decision::Approved);
    receipt.start_admitted = true;
    receipt.source = ApprovalSource::User;
    let mut agent = Agent::with_tool_executor(
        route.model(&base),
        ScriptedTool::from_results([ToolResult::success(REAL_OUTPUT).with_approval(receipt)]),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(ROOT_THREAD, "native-proof").unwrap(),
    )
    .with_auto_compactor(ModelCompactor::new(route.model(&base)), 512 * 1024)
    .unwrap()
    .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
    .unwrap();
    agent.run_turn("Build old context.").await.unwrap();
    agent.run_turn("Read the isolated fixture.").await.unwrap();
    agent
        .run_compaction(&TurnCancellation::new())
        .await
        .unwrap();
    agent.run_turn("Continue the original task.").await.unwrap();
    let (_, executor, history, _) = agent.into_components();
    assert_eq!(executor.received_invocations().len(), 1);

    let reopened = JsonlThreadStore::open(&log).unwrap();
    assert_eq!(history.entries(), reopened.restored_history().entries());
    let matching_output = history
        .entries()
        .iter()
        .find_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) if output.content() == REAL_OUTPUT => {
                Some(output)
            }
            _ => None,
        })
        .expect("portable historic output is still present");
    assert!(matching_output.approval().is_none());
    let records = std::fs::read_to_string(&log).unwrap();
    let raw = records
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|line| {
            line["event"] == "function_call_output" && line.to_string().contains(REAL_OUTPUT)
        })
        .expect("original output remains durable");
    assert!(
        raw["output"]["approval"].is_object() || raw["approval"].is_object(),
        "{raw}"
    );

    let mut model = route.model(&base);
    model
        .sample(fixture_request(
            reopened.restored_history().entries().to_vec(),
            Vec::new(),
        ))
        .await
        .unwrap();
    let captured = read_capture(route, peer);
    let before = item_slots(route, &captured[2]);
    assert!(catalog_item(before, OLD_SEAL) && catalog_item(before, OLD_ITEM));
    assert!(catalog_item(before, REAL_OUTPUT));
    for step in [4, 5] {
        let input = item_slots(route, &captured[step]);
        assert!(catalog_item(input, REAL_OUTPUT) && catalog_item(input, RECENT));
        assert!(!catalog_item(input, OLD_SEAL) && !catalog_item(input, OLD_ITEM));
        assert!(
            input
                .iter()
                .any(|item| item["type"] == "function_call_output"
                    && item["call_id"] == "provider-action-391")
        );
    }
}

const ERROR_NOTE: &str = "[Host tool result: status=error, execution=unknown; check target or receipt before retrying]\n";
const EXCERPT_NOTE: &str =
    "[Host tool result: status=completed, execution=completed; tool contract completed]\n";

#[tokio::test]
async fn fixed_tail_budget_keeps_short_error_and_shortens_large_unicode_output() {
    use crate::{
        Agent, AgentLimits, ConversationCatalog, JsonlThreadStore, ModelCompactor,
        RepositoryBinding, ScriptedTool, SessionIdentity, ToolResult, TurnCancellation,
    };
    const REPLY: &str = "Exact recent assistant explanation.";
    const SHORT: &str = "Short error Δ: fixture absent.";
    let route = Route::CustomResponses;
    let root = tempfile::tempdir().unwrap();
    let repository = root.path().join("repo");
    std::fs::create_dir(&repository).unwrap();
    let repo = RepositoryBinding::new(repository).unwrap();
    let catalog = ConversationCatalog::at(root.path().join("state"), repo).unwrap();
    let mut store = catalog.create(ROOT_THREAD).unwrap();
    // Fork removes this host bookkeeping record. Every later excerpt reference
    // must be remapped with the placements, not copied as a raw log index.
    store
        .ensure_skills_discovery_directory(&root.path().join("skills"))
        .unwrap();
    let log = store.path().to_path_buf();
    let long = format!(
        "LARGE_OUTPUT_HEAD{}OMITTED_MIDDLE{}LARGE_OUTPUT_TAIL",
        "中文🙂".repeat(10_000),
        "恢复🧪".repeat(10_000)
    );
    let text = |id: &str, value: &str| {
        sse(json!({"type":"response.completed","response":{
            "id":id,"status":"completed","output":[{"type":"message","id":format!("item-{id}"),
            "role":"assistant","content":[{"type":"output_text","text":value}]}]
        }}))
    };
    let (base, peer) = mock_sse_sequence(vec![
        text("older", &"old context text ".repeat(20_000)),
        sse(json!({"type":"response.completed","response":{
            "id":"two-calls","status":"completed","output":[
                {"type":"function_call","id":"large","call_id":"budget-large","name":"fixture","arguments":"{}"},
                {"type":"function_call","id":"short","call_id":"budget-short","name":"fixture","arguments":"{}"}
            ]
        }})),
        text("recent-reply", REPLY),
        text("summary", "Old facts summarized."),
        text("resumed", "The next task completed."),
        text("second-summary", "Old."),
        text("second-resume", "Continued without repeating any tool."),
    ]);
    let mut agent = Agent::with_tool_executor(
        route.model(&base),
        ScriptedTool::from_results([ToolResult::success(&long), ToolResult::failure(SHORT)]),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(ROOT_THREAD, "fixed-tail-budget").unwrap(),
    )
    .with_auto_compactor(ModelCompactor::new(route.model(&base)), 850 * 1024)
    .unwrap()
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("Supply older source.").await.unwrap();
    agent
        .run_turn("Read the two fixture results.")
        .await
        .unwrap();
    agent
        .run_compaction(&TurnCancellation::new())
        .await
        .unwrap();
    agent.run_turn("Continue.").await.unwrap();
    agent
        .run_compaction(&TurnCancellation::new())
        .await
        .unwrap();
    agent.run_turn("Finish the same task.").await.unwrap();
    let (_, tools, hot, _) = agent.into_components();
    assert_eq!(tools.received_invocations().len(), 2);
    let captured = read_capture(route, peer);
    assert_eq!(captured.len(), 7);
    let output = |slot: usize, call: &str| {
        item_slots(route, &captured[slot])
            .iter()
            .find(|item| item["type"] == "function_call_output" && item["call_id"] == call)
            .and_then(|result| result["output"].as_str())
    };
    assert_eq!(output(2, "budget-large"), Some(long.as_str()));
    let clipped = output(4, "budget-large").expect("complete batch remains in the tail");
    println!(
        "TAIL_BUDGET before_output_B={} after_output_B={}",
        long.len(),
        clipped.len()
    );
    let estimate = |value: &str| {
        value
            .chars()
            .map(|ch| if ch.is_ascii() { 3u64 } else { 6 })
            .sum::<u64>()
            .div_ceil(10)
    };
    assert!(
        estimate(&long) > 20_000 && estimate(clipped) < 20_000,
        "fixed 20,000 approximate token tail cannot contain an unabridged 200KB output"
    );
    assert!(
        clipped
            .strip_prefix(EXCERPT_NOTE)
            .unwrap()
            .starts_with("LARGE_OUTPUT_HEAD")
            && clipped.ends_with("LARGE_OUTPUT_TAIL")
    );
    assert!(clipped.contains("bytes omitted") && !clipped.contains("OMITTED_MIDDLE"));
    assert_eq!(
        output(4, "budget-short").unwrap().strip_prefix(ERROR_NOTE),
        Some(SHORT)
    );
    assert_eq!(
        output(3, "budget-large"),
        Some(long.as_str()),
        "clipped source remains available in the same tool-free summary request"
    );
    assert!(captured[3]["tools"].as_array().is_none_or(Vec::is_empty));
    assert!(catalog_item(item_slots(route, &captured[4]), REPLY));
    assert!(hot.entries().iter().any(|entry| {
        matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.is_error() && output.content() == SHORT)
    }));
    let second_clipped =
        output(6, "budget-large").expect("second checkpoint still retains the pair");
    assert!(second_clipped.len() <= clipped.len());
    assert_eq!(second_clipped.matches("bytes omitted").count(), 1);
    assert!(!catalog_item(
        item_slots(route, &captured[5]),
        "OMITTED_MIDDLE"
    ));
    assert!(!catalog_item(
        item_slots(route, &captured[6]),
        "OMITTED_MIDDLE"
    ));
    assert_eq!(
        output(6, "budget-short").unwrap().strip_prefix(ERROR_NOTE),
        Some(SHORT)
    );
    let reopened = JsonlThreadStore::open(&log).unwrap();
    assert_eq!(hot.entries(), reopened.restored_history().entries());
    let (cold_chat, _) = capture(
        Route::CustomChat,
        vec![fixture_request(
            reopened.restored_history().entries().to_vec(),
            Vec::new(),
        )],
    )
    .await;
    let cold_items = item_slots(Route::CustomChat, &cold_chat[0]);
    assert!(
        cold_items
            .iter()
            .any(|item| item["role"] == "tool" && item["content"] == second_clipped)
    );
    assert!(!catalog_item(cold_items, "OMITTED_MIDDLE"));
    assert!(catalog_item(cold_items, SHORT));
    let raw_source = std::fs::read(&log).unwrap();
    assert!(
        std::str::from_utf8(&raw_source)
            .unwrap()
            .contains("OMITTED_MIDDLE")
    );
    catalog
        .fork_conversation(
            ROOT_THREAD,
            "fork-tail-budget",
            None,
            Some(&reopened.read_handle()),
        )
        .unwrap();
    assert_eq!(
        std::fs::read(&log).unwrap(),
        raw_source,
        "fork leaves the source bytes untouched"
    );

    let fork_path = catalog.workspace_dir().join("fork-tail-budget.jsonl");
    let fork = JsonlThreadStore::open(&fork_path).unwrap();
    let excerpts = |path: &std::path::Path| {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter_map(|record| record["tool_window"]["output_excerpts"].as_array().cloned())
            .flatten()
            .map(|reference| reference["sequence"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let source_refs = excerpts(&log);
    let fork_refs = excerpts(&fork_path);
    assert!(!source_refs.is_empty());
    assert_eq!(source_refs.len(), fork_refs.len());
    assert_ne!(source_refs, fork_refs);
    let fork_outputs = fork
        .restored_history()
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some((output.content(), output.is_error())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        fork_outputs,
        [
            (second_clipped.strip_prefix(EXCERPT_NOTE).unwrap(), false),
            (SHORT, true)
        ]
    );
}

#[tokio::test]
async fn tail_pressure_shortens_large_output_before_touching_a_short_error() {
    let short = format!("short error {}", "e".repeat(108));
    assert_eq!(short.len(), 120);
    assert_tail_pressure_keeps_short_error(short).await;
}

#[tokio::test]
async fn unicode_excerpt_must_not_add_to_the_canonical_tail_estimate() {
    let short = "🙂".repeat(15);
    assert_eq!(short.len(), 60);
    assert_tail_pressure_keeps_short_error(short).await;
}

async fn assert_tail_pressure_keeps_short_error(short: String) {
    use crate::history::{
        CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ProviderCallId,
    };
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, ModelCompactor, RepositoryBinding, ScriptedTool,
        SessionIdentity, ToolResult, TurnCancellation,
    };
    let route = Route::CustomResponses;
    let long = "large-text".repeat(20_000);
    let call = |i, id| FunctionCall::new(CallId::new(i), ProviderCallId::new(id), "fixture", "{}");
    let batch = FunctionCallBatch::new(vec![call(1, "large"), call(2, "short")]);
    // Choose a real transcript whose remaining tail room can preserve a
    // minimally excerpted large result plus this entire short error. At the
    // old shared ceiling both results were excerpted even though not needed.
    let minimum_group = vec![
        HistoryEntry::FunctionCallBatch(batch),
        HistoryEntry::FunctionCallOutput(
            FunctionCallOutput::success(CallId::new(1), &long)
                .portable(CallId::new(1), Some((5, 5)))
                .unwrap(),
        ),
        HistoryEntry::FunctionCallOutput(FunctionCallOutput::failure(CallId::new(2), &short)),
    ];
    let size = |reply_len: usize| {
        let mut entries = minimum_group.clone();
        entries.push(HistoryEntry::AssistantMessage("r".repeat(reply_len)));
        fixture_request(entries, Vec::new()).estimated_history_tokens()
    };
    let mut lower = 0;
    let mut upper = 70_000usize;
    while lower < upper {
        let middle = lower + (upper - lower).div_ceil(2);
        if size(middle) <= 20_000 {
            lower = middle;
        } else {
            upper = middle - 1;
        }
    }
    assert_eq!(size(lower), 20_000);
    let text = |id: &str, value: &str| {
        sse(json!({"type":"response.completed","response":{
            "id":id,"status":"completed","output":[{"type":"message","id":format!("item-{id}"),
            "role":"assistant","content":[{"type":"output_text","text":value}]}]
        }}))
    };
    let root = tempfile::tempdir().unwrap();
    let repository = root.path().join("repo");
    std::fs::create_dir(&repository).unwrap();
    let repo = RepositoryBinding::new(repository).unwrap();
    let log = root.path().join("thread.jsonl");
    let (base, peer) = mock_sse_sequence(vec![
        text("older", &"old context ".repeat(20_000)),
        sse(json!({"type":"response.completed","response":{
            "id":"two-calls","status":"completed","output":[
                {"type":"function_call","id":"item-large","call_id":"large","name":"fixture","arguments":"{}"},
                {"type":"function_call","id":"item-short","call_id":"short","name":"fixture","arguments":"{}"}
            ]
        }})),
        text("recent-near-cap", &"r".repeat(lower)),
        text("summary", "Old facts summarized."),
        text("resumed", "The next task completed."),
    ]);
    let mut agent = Agent::with_tool_executor(
        route.model(&base),
        ScriptedTool::from_results([ToolResult::success(&long), ToolResult::failure(&short)]),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new(ROOT_THREAD, "tail-priority").unwrap(),
    )
    .with_auto_compactor(ModelCompactor::new(route.model(&base)), 850 * 1024)
    .unwrap()
    .with_thread_store(JsonlThreadStore::create(&log, ROOT_THREAD, &repo).unwrap())
    .unwrap();
    agent.run_turn("Older context.").await.unwrap();
    agent.run_turn("Read the pair.").await.unwrap();
    agent
        .run_compaction(&TurnCancellation::new())
        .await
        .unwrap();
    agent.run_turn("Continue.").await.unwrap();
    let (_, tools, _, _) = agent.into_components();
    assert_eq!(tools.received_invocations().len(), 2);
    let captured = read_capture(route, peer);
    let first_resume = item_slots(route, &captured[4]);
    let paired = |id| {
        first_resume
            .iter()
            .filter(|item| item["call_id"] == id)
            .map(|item| item["type"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    println!(
        "TAIL_PRESSURE short_orig_B={} large_records={} short_records={}",
        short.len(),
        paired("large").len(),
        paired("short").len()
    );
    for id in ["large", "short"] {
        assert_eq!(paired(id), ["function_call", "function_call_output"]);
    }
    let seen = |id| {
        first_resume
            .iter()
            .find(|item| item["type"] == "function_call_output" && item["call_id"] == id)
            .and_then(|item| item["output"].as_str())
            .unwrap()
    };
    assert!(seen("large").contains("bytes omitted"));
    println!(
        "TAIL_PRIORITY short_orig_B={} short_resume_B={} short_contains_marker={}",
        short.len(),
        seen("short").len(),
        seen("short").contains("bytes omitted")
    );
    assert_eq!(seen("short").strip_prefix(ERROR_NOTE).unwrap(), short);
}
