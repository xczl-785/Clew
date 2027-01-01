use super::*;
use crate::{
    AssistantState, ConfiguredModelConfig, FunctionCall, FunctionCallBatch, FunctionCallOutput,
    ModelAuth, ModelProtocol, ModelRequest, ProviderCallId, ReasoningDialect, ReasoningOptions,
    ReasoningPolicy, ReasoningState, ResponsesReplyState,
};

fn scope() -> ResponsesReplayScope {
    ResponsesReplayScope {
        connection: "account-a".to_owned(),
        endpoint: "https://fixture.invalid/responses".to_owned(),
        model: "model-a".to_owned(),
    }
}

fn native_batch(id: u64, prefix: &str, wire: &str) -> Vec<HistoryEntry> {
    let saved = ResponsesReplyState::new(scope(), format!("{prefix}-reply"), vec![
        json!({"type":"reasoning","id":format!("{prefix}-reason"),"summary":[{"type":"summary_text","text":"summary evidence"}],"content":[{"type":"reasoning_text","text":"readable detail"}],"encrypted_content":"opaque-secret"}),
        json!({"type":"message","id":format!("{prefix}-message"),"role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking file"}]}),
        json!({"type":"function_call","id":format!("{prefix}-call"),"call_id":wire,"name":"read_file","arguments":"{}","namespace":"functions"}),
    ]).unwrap();
    vec![
        HistoryEntry::FunctionCallBatch(
            FunctionCallBatch::new(vec![FunctionCall::new(
                CallId::new(id),
                ProviderCallId::new(wire),
                "read_file",
                "{}",
            )])
            .with_state(AssistantState {
                responses: Some(saved),
                ..AssistantState::default()
            }),
        ),
        HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
            CallId::new(id),
            format!("actual result {id}"),
        )),
    ]
}

fn request(history: Vec<HistoryEntry>) -> ModelRequest {
    ModelRequest::new(
        "instructions".to_owned(),
        history,
        vec![crate::ToolSpec::new(
            "read_file",
            "read a file",
            json!({"type":"object"}),
        )],
    )
}

fn thinking() -> ReasoningOptions {
    ReasoningOptions {
        dialect: Some(ReasoningDialect::Deepseek),
        policy: ReasoningPolicy::Enabled { effort: None },
    }
}

fn world_snapshot(environment: &str) -> crate::world_state::WorldStateSnapshot {
    crate::world_state::WorldStateSnapshot {
        sections: std::collections::BTreeMap::from([
            (
                crate::world_state::WorldStateSectionId::Environment,
                environment.to_owned(),
            ),
            (
                crate::world_state::WorldStateSectionId::Permissions,
                "network denied".to_owned(),
            ),
        ]),
        ..Default::default()
    }
}

fn world_state_wire_bodies(request: &ModelRequest) -> Vec<(Value, &'static str, usize)> {
    let mut bodies = Vec::new();
    for protocol in [ModelProtocol::ChatCompletions, ModelProtocol::Responses] {
        let config = ConfiguredModelConfig::new(
            "fixture-model",
            "https://fixture.invalid/v1/",
            ModelAuth::None,
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(1),
            100,
            json!({}),
        )
        .unwrap()
        .with_protocol(protocol);
        let (custom, array, start) = match protocol {
            ModelProtocol::ChatCompletions => (
                crate::model::chat_wire::request_body(
                    request,
                    "fixture-model",
                    100,
                    &json!({}),
                    &ReasoningOptions::default(),
                )
                .unwrap(),
                "messages",
                1,
            ),
            ModelProtocol::Responses => (
                crate::model::responses::request_body(request, "fixture-model", 100, &json!({}))
                    .unwrap(),
                "input",
                0,
            ),
            ModelProtocol::GeminiGenerateContent | ModelProtocol::AnthropicMessages => {
                unreachable!("fixture uses the two compatible protocols")
            }
        };
        bodies.push((custom, array, start));
        bodies.push((
            crate::model::sdk_stream::request_body(request, &config, crate::SdkProvider::OpenAI)
                .unwrap(),
            array,
            start,
        ));
    }
    bodies
}

#[test]
fn world_state_is_host_authored_in_actual_custom_and_sdk_wire_requests() {
    let update = world_snapshot("workspace A").full_update();
    let rendered = update.render();
    let req = request(vec![
        HistoryEntry::WorldState(update),
        HistoryEntry::UserMessage("actual task".into()),
    ]);
    for (body, array, start) in world_state_wire_bodies(&req) {
        let messages = body[array].as_array().unwrap();
        assert_eq!(messages[start]["content"], rendered);
        assert!(matches!(
            messages[start]["role"].as_str(),
            Some("system" | "developer")
        ));
        assert_eq!(messages[start + 1]["role"], "user");
        assert_eq!(messages[start + 1]["content"], "actual task");
        if array == "input" {
            assert_eq!(messages[start]["role"], "developer");
        }
    }
}

#[test]
fn world_state_changes_append_without_rewriting_wire_prefix_or_tool_declarations() {
    let initial = world_snapshot("workspace A");
    let mut history = vec![
        HistoryEntry::WorldState(initial.full_update()),
        HistoryEntry::UserMessage("task".into()),
        HistoryEntry::AssistantMessage("working".into()),
    ];
    let before = world_state_wire_bodies(&request(history.clone()));
    let changed = world_snapshot("workspace B")
        .update_from(Some(&initial))
        .unwrap();
    let rendered = changed.render();
    history.push(HistoryEntry::WorldState(changed));
    let after = world_state_wire_bodies(&request(history));
    for ((before, array, _), (after, after_array, _)) in before.into_iter().zip(after) {
        assert_eq!(array, after_array);
        let prefix = before[array].as_array().unwrap();
        let actual = after[array].as_array().unwrap();
        assert_eq!(&actual[..prefix.len()], prefix);
        assert_eq!(actual.len(), prefix.len() + 1);
        assert_eq!(actual.last().unwrap()["content"], rendered);
        assert_eq!(before["tools"], after["tools"]);
        assert_eq!(before["instructions"], after["instructions"]);
    }
}

#[test]
fn incremental_catalog_keeps_responses_prefix_and_native_call_pairs() {
    let builtin = crate::ToolSpec::new("read_file", "read", json!({"type":"object"}));
    let added = crate::ToolSpec::new("mcp_board_get", "read board", json!({"type":"object"}));
    let mut initial = world_snapshot("workspace");
    initial.set_tool_catalog(std::slice::from_ref(&builtin));
    let legacy_call = native_batch(1, "prior", "call_prior");
    let mut history = vec![
        HistoryEntry::WorldState(initial.full_update()),
        HistoryEntry::UserMessage("read".into()),
    ];
    history.extend(legacy_call);
    let initial_request = request(history.clone())
        .with_cache_root_thread_id(Some("stable-root".into()))
        .with_incremental_tool_declarations(true);

    let mut enlarged = initial.clone();
    enlarged.set_tool_catalog(&[builtin, added]);
    history.push(HistoryEntry::UserMessage("read board".into()));
    history.push(HistoryEntry::WorldState(
        enlarged.update_from(Some(&initial)).unwrap(),
    ));
    let next_request = request(history.clone())
        .with_cache_root_thread_id(Some("stable-root".into()))
        .with_incremental_tool_declarations(true);

    let responses = |request| {
        crate::model::responses::request_body(request, "test-model", 100, &json!({})).unwrap()
    };
    let before = responses(&initial_request);
    let after = responses(&next_request);
    assert!(before.get("tools").is_none() && after.get("tools").is_none());
    assert_eq!(before["prompt_cache_key"], after["prompt_cache_key"]);
    let prefix = before["input"].as_array().unwrap();
    let actual = after["input"].as_array().unwrap();
    assert!(actual.starts_with(prefix));
    assert_eq!(
        serde_json::to_vec(prefix).unwrap(),
        serde_json::to_vec(&actual[..prefix.len()]).unwrap(),
    );
    let added = actual.last().unwrap();
    assert_eq!(added["type"], "additional_tools");
    assert_eq!(added["tools"].as_array().unwrap().len(), 1);
    assert_eq!(added["tools"][0]["name"], "mcp_board_get");

    let native = |request| {
        responses_request_input_with_tools(request, Some(&scope()), false, Some("functions"))
            .unwrap()
    };
    let native_before = native(&initial_request);
    let native_after = native(&next_request);
    assert!(native_after.starts_with(&native_before));
    assert!(
        native_before
            .iter()
            .any(|item| item["call_id"] == "call_prior" && item["type"] == "function_call_output")
    );
    let namespace = &native_after.last().unwrap()["tools"][0];
    assert_eq!(namespace["name"], "functions");
    assert_eq!(namespace["tools"][0]["name"], "mcp_board_get");

    history.push(HistoryEntry::WorldState(
        initial.update_from(Some(&enlarged)).unwrap(),
    ));
    let withdrawn = native(&request(history).with_incremental_tool_declarations(true));
    assert!(withdrawn.starts_with(&native_after));
    assert!(
        withdrawn.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("functions.mcp_board_get")
    );
}

#[test]
fn per_request_host_tool_does_not_change_frozen_session_or_history() {
    let existing = request(vec![
        HistoryEntry::UserMessage("old work".into()),
        HistoryEntry::AssistantMessage("completed earlier".into()),
    ]);
    let unarmed = existing.clone().with_preserved_tool_prefix(true);
    let spec = crate::ToolSpec::new(
        "browser_control",
        "only for an authorized dev view",
        json!({"type":"object"}),
    );
    let armed = unarmed.clone().with_request_local_tools(vec![spec.clone()]);
    let revoked = armed.clone().with_request_local_tools(Vec::new());
    assert_eq!(armed.tools().len(), 1);
    let off = world_state_wire_bodies(&unarmed);
    let on = world_state_wire_bodies(&armed);
    let after = world_state_wire_bodies(&revoked);
    for (((before, array, _), (armed, _, _)), (revoked, _, _)) in off.into_iter().zip(on).zip(after)
    {
        assert_eq!(before, revoked);
        assert_eq!(before[array], armed[array]);
        assert!(!before["tools"].to_string().contains("browser_control"));
        let tools = armed["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0], before["tools"][0]);
        assert!(tools[1].to_string().contains("browser_control"));
    }

    // Independently of the native catalog, an incremental window with no
    // top-level stable declarations must still get the local request grant.
    let incremental = existing
        .with_incremental_tool_declarations(true)
        .with_request_local_tools(vec![spec]);
    let body =
        crate::model::responses::request_body(&incremental, "fixture", 100, &json!({})).unwrap();
    assert_eq!(body["tools"].as_array().unwrap().len(), 1);
    assert_eq!(body["tools"][0]["name"], "browser_control");
    assert!(!body["input"].to_string().contains("browser_control"));
}

#[test]
fn updated_request_local_display_contract_replaces_the_retired_legacy_slot() {
    // Opening a saved Desktop conversation must discover the current schema
    // without compaction or duplicate declarations by name.
    let original = crate::ToolSpec::new(
        "open_in_clew",
        "legacy file source display",
        json!({"type":"object","properties":{"kind":{"enum":["file","web"]}}}),
    );
    let current = crate::ToolSpec::new(
        "open_in_clew",
        "current view",
        json!({"type":"object","properties":{"kind":{"enum":["file","web","local_page"]}}}),
    );
    let fixed = crate::ToolSpec::new("stable_neighbor", "another tool", json!({"type":"object"}));
    let frozen = ModelRequest::new(
        "fixture".into(),
        vec![HistoryEntry::UserMessage("retained chat".into())],
        vec![original.clone(), fixed.clone()],
    )
    .with_preserved_tool_prefix(true)
    .with_request_local_tools(vec![current.clone()]);
    for (body, array, _) in world_state_wire_bodies(&frozen) {
        let tools = body["tools"].as_array().unwrap();
        assert_eq!(
            tools.len(),
            2,
            "only one declaration for the same stable name"
        );
        assert!(tools[0].to_string().contains("local_page"));
        assert!(tools[1].to_string().contains("stable_neighbor"));
        assert!(body[array].to_string().contains("retained chat"));
    }

    let mut historic = crate::world_state::WorldStateSnapshot::default();
    historic.set_tool_catalog(&[original, fixed]);
    let native = ModelRequest::new(
        "fixture".into(),
        vec![HistoryEntry::WorldState(historic.full_update())],
        vec![],
    )
    .with_incremental_tool_declarations(true)
    .with_request_local_tools(vec![current]);
    let wire = crate::model::responses::request_body(&native, "fixture", 100, &json!({})).unwrap();
    assert_eq!(wire["tools"].as_array().unwrap().len(), 1);
    assert!(wire["tools"].to_string().contains("local_page"));
    assert!(wire["input"].to_string().contains("stable_neighbor"));
    assert!(!wire["input"].to_string().contains("open_in_clew"));
}

#[test]
fn dormant_desktop_tools_do_not_return_from_a_saved_advertisement() {
    let open = crate::ToolSpec::new(
        "open_in_clew",
        "retired host declaration",
        json!({"type":"object"}),
    );
    let fixed = crate::ToolSpec::new(
        "stable_neighbor",
        "normal repository tool",
        json!({"type":"object"}),
    );
    let frozen = ModelRequest::new(
        "fixture".into(),
        vec![HistoryEntry::UserMessage("retained chat".into())],
        vec![open.clone(), fixed.clone()],
    )
    .with_preserved_tool_prefix(true);
    for (wire, _, _) in world_state_wire_bodies(&frozen) {
        assert!(!wire["tools"].to_string().contains("open_in_clew"));
        assert!(wire["tools"].to_string().contains("stable_neighbor"));
    }

    let mut historic = crate::world_state::WorldStateSnapshot::default();
    historic.set_tool_catalog(&[open, fixed]);
    let native = ModelRequest::new(
        "fixture".into(),
        vec![HistoryEntry::WorldState(historic.full_update())],
        vec![],
    )
    .with_incremental_tool_declarations(true);
    let wire = crate::model::responses::request_body(&native, "fixture", 100, &json!({})).unwrap();
    assert!(!wire["input"].to_string().contains("open_in_clew"));
    assert!(wire["input"].to_string().contains("stable_neighbor"));
}

#[test]
fn legacy_responses_keep_ordered_top_level_tools_when_appending_an_mcp_tool() {
    use crate::world_state::WorldStateToolDeclaration;

    let specs = vec![
        crate::ToolSpec::new("search", "look up a file", json!({"type":"object"})),
        crate::ToolSpec::new("read", "read a file", json!({"type":"object"})),
    ];
    let initial = world_snapshot("workspace");
    let mut history = vec![
        HistoryEntry::WorldState(initial.full_update()),
        HistoryEntry::UserMessage("question".into()),
        HistoryEntry::AssistantMessage("answer".into()),
    ];
    let body = |history, prefix, incremental| {
        let request = ModelRequest::new("instructions".into(), history, specs.clone())
            .with_incremental_tool_declarations(incremental)
            .with_preserved_tool_prefix(prefix);
        crate::model::responses::request_body(&request, "fixture", 100, &json!({})).unwrap()
    };
    let before = body(history.clone(), false, false);
    let mut adopted = initial.clone();
    adopted.tool_prefix = Some(
        specs
            .iter()
            .map(WorldStateToolDeclaration::from_spec)
            .collect(),
    );
    let mut now = specs.clone();
    now.push(crate::ToolSpec::new(
        "mcp_board_get",
        "read board",
        json!({"type":"object"}),
    ));
    adopted.set_tool_catalog(&now);
    history.push(HistoryEntry::UserMessage("read board".into()));
    history.push(HistoryEntry::WorldState(
        adopted.update_from(Some(&initial)).unwrap(),
    ));
    let after = body(history, true, true);
    assert_eq!(
        serde_json::to_vec(&before["tools"]).unwrap(),
        serde_json::to_vec(&after["tools"]).unwrap()
    );
    let prefix = before["input"].as_array().unwrap();
    let input = after["input"].as_array().unwrap();
    assert_eq!(
        serde_json::to_vec(prefix).unwrap(),
        serde_json::to_vec(&input[..prefix.len()]).unwrap()
    );
    assert_eq!(input.last().unwrap()["type"], "additional_tools");
    assert_eq!(input.last().unwrap()["tools"].as_array().unwrap().len(), 1);
    assert_eq!(input.last().unwrap()["tools"][0]["name"], "mcp_board_get");
}

#[test]
fn responses_hybrid_withdraws_changed_top_level_tools_without_replacing_the_prefix() {
    use crate::world_state::WorldStateToolDeclaration;

    let name = "mcp__board__get";
    let original = crate::ToolSpec::new(
        name,
        "Original",
        json!({"type":"object","properties":{"label":{"type":"string"}}}),
    );
    let replacement = crate::ToolSpec::new(
        name,
        "Replacement",
        json!({"type":"object","properties":{"revision":{"type":"string"}}}),
    );
    let appended = crate::ToolSpec::new("mcp__board__list", "List", json!({"type":"object"}));
    let mut before = world_snapshot("workspace");
    before.tool_prefix = Some(vec![WorldStateToolDeclaration::from_spec(&original)]);
    before.set_tool_catalog(std::slice::from_ref(&original));
    let mut history = vec![HistoryEntry::WorldState(before.full_update())];
    let request = |history| {
        ModelRequest::new("instructions".into(), history, vec![original.clone()])
            .with_incremental_tool_declarations(true)
            .with_preserved_tool_prefix(true)
    };
    let body = |req: &ModelRequest| {
        crate::model::responses::request_body(req, "fixture", 100, &json!({})).unwrap()
    };
    let earlier = body(&request(history.clone()));

    let mut after = before.clone();
    after.tool_prefix_replacements_blocked = true;
    after.set_tool_catalog(&[replacement, appended.clone()]);
    history.push(HistoryEntry::WorldState(
        after.update_from(Some(&before)).unwrap(),
    ));
    let replaced = request(history.clone());
    assert_eq!(
        replaced.frozen_mcp_declarations().unwrap(),
        vec![appended.clone()]
    );
    let later = body(&replaced);
    assert_eq!(earlier["tools"], later["tools"]);
    assert!(
        later["input"]
            .as_array()
            .unwrap()
            .starts_with(earlier["input"].as_array().unwrap())
    );
    let new_items =
        &later["input"].as_array().unwrap()[earlier["input"].as_array().unwrap().len()..];
    assert_eq!(new_items[0]["tools"].as_array().unwrap().len(), 1);
    assert_eq!(new_items[0]["tools"][0]["name"], appended.name());
    assert!(new_items[1]["content"].as_str().unwrap().contains(name));

    let mut revived = after.clone();
    revived.set_tool_catalog(&[original.clone(), appended]);
    history.push(HistoryEntry::WorldState(
        revived.update_from(Some(&after)).unwrap(),
    ));
    let restored = body(&request(history));
    let last = restored["input"].as_array().unwrap().last().unwrap();
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .contains("available again")
    );
    assert!(last["content"].as_str().unwrap().contains(name));
    assert!(last.get("tools").is_none());
}

#[test]
fn inherited_mcp_catalog_requires_a_live_dispatch_prefix_on_anthropic_and_gemini() {
    use crate::model::{AnthropicModelConfig, GeminiModelConfig, GeminiRoute};
    use std::time::Duration;
    let timeout = Duration::from_secs(1);
    let anthropic =
        AnthropicModelConfig::new("fixture", "fixture-only".into(), 1024, timeout, timeout)
            .unwrap();
    let gemini = GeminiModelConfig {
        route: GeminiRoute::Developer,
        model_name: "gemini-2.5-flash".into(),
        max_output_tokens: 1024,
        connect_timeout: timeout,
        read_timeout: timeout,
        replay_scope: "a".repeat(64),
        thinking: None,
        image_input: None,
    };
    let mcp = crate::ToolSpec::new("mcp__board__get", "get board", json!({"type":"object"}));
    for dispatch in [false, true] {
        let mut before = world_snapshot("workspace");
        let tools = if dispatch {
            let gateway = crate::tools::mcp_dispatch_specification();
            before.tool_prefix = Some(vec![
                crate::world_state::WorldStateToolDeclaration::from_spec(&gateway),
            ]);
            vec![gateway]
        } else {
            vec![crate::ToolSpec::new(
                "read_file",
                "read",
                json!({"type":"object"}),
            )]
        };
        before.set_tool_catalog(std::slice::from_ref(&mcp));
        let mut after = before.clone();
        after.set_tool_catalog(&[]);
        let history = vec![
            HistoryEntry::UserMessage("question".into()),
            HistoryEntry::WorldState(before.full_update()),
            HistoryEntry::AssistantMessage("answer".into()),
            HistoryEntry::UserMessage("continue".into()),
            HistoryEntry::WorldState(after.update_from(Some(&before)).unwrap()),
        ];
        let request = ModelRequest::new("instructions".into(), history, tools)
            .with_preserved_tool_prefix(dispatch);
        for (body, key) in [
            (anthropic.request_body(&request).unwrap(), "messages"),
            (gemini.request_body(&request).unwrap(), "contents"),
        ] {
            let messages = body[key].to_string();
            assert_eq!(
                body["tools"].to_string().contains("call_mcp_tool"),
                dispatch
            );
            assert_eq!(messages.contains("call_mcp_tool"), dispatch);
            assert_eq!(
                messages.matches("mcp__board__get").count(),
                if dispatch { 2 } else { 0 }
            );
        }
    }
}

#[test]
fn chat_mcp_dispatch_keeps_serialized_tools_and_messages_when_the_catalog_changes() {
    let gateway = crate::tools::mcp_dispatch_specification();
    let mut before = world_snapshot("workspace");
    before.tool_prefix = Some(vec![
        crate::world_state::WorldStateToolDeclaration::from_spec(&gateway),
    ]);
    before.set_tool_catalog(&[]);

    let mut history = vec![
        HistoryEntry::UserMessage("question".into()),
        HistoryEntry::WorldState(before.full_update()),
        HistoryEntry::AssistantMessage("answer".into()),
    ];
    let body = |history| {
        let request = ModelRequest::new("instructions".into(), history, vec![gateway.clone()])
            .with_preserved_tool_prefix(true);
        crate::model::chat_wire::request_body(
            &request,
            "fixture",
            100,
            &json!({}),
            &Default::default(),
        )
        .unwrap()
    };
    let baseline = body(history.clone());
    let mut after = before.clone();
    let mcp = crate::ToolSpec::new("mcp__board__get", "get board", json!({"type":"object"}));
    after.set_tool_catalog(&[mcp]);
    history.push(HistoryEntry::UserMessage("get board".into()));
    history.push(HistoryEntry::WorldState(
        after.update_from(Some(&before)).unwrap(),
    ));
    let next = body(history.clone());

    let mut removed = after.clone();
    removed.set_tool_catalog(&[]);
    history.push(HistoryEntry::WorldState(
        removed.update_from(Some(&after)).unwrap(),
    ));
    let withdrawn = body(history);
    assert_eq!(baseline["tools"], next["tools"]);
    assert_eq!(baseline["tools"], withdrawn["tools"]);
    assert_eq!(baseline["tools"][0]["function"]["name"], "call_mcp_tool");
    let original_messages = baseline["messages"].as_array().unwrap();
    let appended_messages = next["messages"].as_array().unwrap();
    assert!(appended_messages.starts_with(original_messages));
    let notice = appended_messages.last().unwrap();
    assert_eq!(notice["role"], "system");
    let notice = notice["content"].as_str().unwrap();
    assert!(notice.contains("mcp__board__get"));
    assert!(notice.contains("parameters"));
    let withdrawal_messages = withdrawn["messages"].as_array().unwrap();
    assert!(withdrawal_messages.starts_with(appended_messages));
    let notice = withdrawal_messages.last().unwrap()["content"]
        .as_str()
        .unwrap();
    assert!(notice.contains(r#""removed":["mcp__board__get"]"#));
}

#[test]
fn world_state_counts_toward_canonical_and_projected_request_capacity() {
    let baseline = request(vec![HistoryEntry::UserMessage("task".into())]);
    let update = world_snapshot(&"host state \"甲\"\\\n".repeat(100)).full_update();
    let rendered = update.render();
    let with_state = request(vec![
        HistoryEntry::UserMessage("task".into()),
        HistoryEntry::WorldState(update),
    ]);
    assert!(with_state.encoded_size_bytes() >= baseline.encoded_size_bytes() + rendered.len());
    assert!(
        crate::model::chat::estimate_request_tokens(&with_state)
            > crate::model::chat::estimate_request_tokens(&baseline)
    );
    for (body, array, _) in world_state_wire_bodies(&with_state) {
        assert_eq!(
            body[array].as_array().unwrap().last().unwrap()["content"],
            rendered
        );
    }
}

#[test]
fn invalid_world_state_update_is_rejected_before_projection() {
    let invalid = crate::world_state::WorldStateUpdate {
        snapshot: world_snapshot("workspace"),
        changed: vec![],
        project_rules_changed: false,
        tool_prefix_rebased: false,
        tool_catalog_delta: None,
        mcp_service_delta: Default::default(),
    };
    assert!(project(&[HistoryEntry::WorldState(invalid)], None).is_err());
}

#[test]
fn world_state_append_preserves_native_responses_items_and_call_output_pair() {
    let initial = world_snapshot("workspace A");
    let mut history = vec![
        HistoryEntry::WorldState(initial.full_update()),
        HistoryEntry::UserMessage("read file".into()),
    ];
    history.extend(native_batch(1, "world-state", "world-state-wire"));
    let before = responses_input(&history, Some(&scope())).unwrap();
    history.push(HistoryEntry::WorldState(
        world_snapshot("workspace B")
            .update_from(Some(&initial))
            .unwrap(),
    ));
    let after = responses_input(&history, Some(&scope())).unwrap();
    assert_eq!(&after[..before.len()], before);
    assert_eq!(after.last().unwrap()["role"], "developer");
    assert_eq!(
        after
            .iter()
            .filter(|item| item["type"] == "function_call")
            .count(),
        1
    );
    assert_eq!(
        after
            .iter()
            .filter(|item| item["type"] == "function_call_output")
            .count(),
        1
    );
}

#[test]
fn project_rule_slot_is_appended_after_native_call_output_pairs() {
    use crate::world_state::{ProjectRuleVersion, WorldStateSnapshot};
    use std::collections::BTreeMap;

    let mut history = vec![HistoryEntry::UserMessage("task".to_owned())];
    history.extend(native_batch(1, "a", "wire-a"));
    let original = responses_input(&history, Some(&scope())).unwrap();

    let index = history.len();
    let state = WorldStateSnapshot {
        project_rules: Some(ProjectRuleVersion {
            epoch: 1,
            revision: Some("a".repeat(64)),
            projection_scope: None,
        }),
        ..WorldStateSnapshot::default()
    };
    history.push(HistoryEntry::WorldState(state.full_update()));
    history.push(HistoryEntry::UserMessage("next task".to_owned()));
    let rules = "PROJECT_RULE: preserve user work";
    let req = request(history.clone())
        .with_project_rule_messages(BTreeMap::from([(index, ProjectRuleMessage::new(rules))]));
    let projected = responses_request_input(&req, Some(&scope())).unwrap();

    assert_eq!(&projected[..original.len()], original);
    assert_eq!(
        &projected[original.len()..],
        [
            json!({"role":"user","content":rules}),
            json!({"role":"user","content":"next task"}),
        ]
    );
    assert_eq!(req.history(), history);
}

#[test]
fn native_to_chat_to_native_preserves_sources_and_all_readable_parts() {
    let mut history = vec![HistoryEntry::UserMessage("read it".to_owned())];
    history.extend(native_batch(1, "a", "wire-a"));
    let before = history.clone();
    let native = responses_input(&history, Some(&scope())).unwrap();
    let chat = crate::model::chat_wire::request_body(
        &request(history.clone()),
        "deepseek",
        100,
        &json!({}),
        &thinking(),
    )
    .unwrap();
    assert_eq!(
        chat["messages"][2]["reasoning_content"],
        "summary evidence\nreadable detail"
    );
    assert_eq!(
        chat["messages"][2]["content"],
        "[Historical assistant progress]\nchecking file"
    );
    assert_eq!(chat["messages"][2]["tool_calls"][0]["id"], "wire-a");
    assert_eq!(chat["messages"][3]["tool_call_id"], "wire-a");
    assert_eq!(chat["messages"][3]["content"], "actual result 1");
    assert!(!chat.to_string().contains("opaque-secret"));
    history.push(HistoryEntry::AssistantMessageWithState {
        content: "DeepSeek answer".to_owned(),
        state: AssistantState {
            reasoning: Some(ReasoningState {
                dialect: ReasoningDialect::Deepseek,
                content: "new readable thought".to_owned(),
            }),
            ..AssistantState::default()
        },
    });
    let returned = responses_input(&history, Some(&scope())).unwrap();
    assert_eq!(&returned[..native.len()], native.as_slice());
    assert!(
        returned.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("DeepSeek answer")
    );
    assert!(
        returned[returned.len() - 2]["content"]
            .as_str()
            .unwrap()
            .contains("Historical assistant reasoning")
    );
    assert_eq!(&history[..before.len()], before.as_slice());
}

#[test]
fn responses_off_and_undeclared_chat_preserve_reasoning_as_labeled_assistant_content() {
    let history = native_batch(1, "a", "wire-a");
    let req = request(history.clone());
    let off = crate::model::responses::request_body(&req, "off-model", 100, &json!({})).unwrap();
    let input = off["input"].as_array().unwrap();
    assert!(
        input[0]["content"]
            .as_str()
            .unwrap()
            .contains("summary evidence")
    );
    assert!(
        input[1]["content"]
            .as_str()
            .unwrap()
            .contains("readable detail")
    );
    assert_eq!(input[2]["content"], "checking file");
    assert_eq!(input[3]["type"], "function_call");
    assert_eq!(input[4]["call_id"], input[3]["call_id"]);
    assert!(!off.to_string().contains("opaque-secret"));
    let chat = crate::model::chat_wire::request_body(
        &req,
        "plain-chat",
        100,
        &json!({}),
        &ReasoningOptions::default(),
    )
    .unwrap();
    assert!(chat["messages"][1].get("reasoning_content").is_none());
    assert!(
        chat["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("readable detail")
    );
    assert_eq!(history, req.history());
}

#[test]
fn missing_thought_is_only_an_empty_target_field_and_does_not_block_receipt() {
    let history = vec![HistoryEntry::AssistantMessage("old answer".to_owned())];
    let req = request(history.clone());
    let chat =
        crate::model::chat_wire::request_body(&req, "deepseek", 100, &json!({}), &thinking())
            .unwrap();
    assert_eq!(chat["messages"][1]["reasoning_content"], "");
    assert_eq!(history, req.history());
    assert!(
        thinking()
            .validate_received(&AssistantState::default(), true, false)
            .is_ok()
    );
    thinking().validate_history(&history, true).unwrap();
}

#[test]
fn off_and_tool_free_summary_preserve_readable_thoughts_in_assistant_content() {
    let history = native_batch(1, "a", "wire-a");
    let off = ReasoningOptions {
        dialect: Some(ReasoningDialect::Deepseek),
        policy: ReasoningPolicy::Off,
    };
    for (req, policy) in [
        (request(history.clone()), off),
        (
            ModelRequest::new("summarize".to_owned(), history.clone(), vec![]),
            thinking(),
        ),
    ] {
        let body =
            crate::model::chat_wire::request_body(&req, "deepseek", 100, &json!({}), &policy)
                .unwrap();
        let assistant = &body["messages"][1];
        assert!(
            assistant["content"]
                .as_str()
                .unwrap()
                .contains("Historical assistant reasoning")
        );
        assert!(
            assistant["content"]
                .as_str()
                .unwrap()
                .contains("summary evidence")
        );
        assert!(
            assistant["content"]
                .as_str()
                .unwrap()
                .contains("readable detail")
        );
        assert!(
            assistant["content"]
                .as_str()
                .unwrap()
                .contains("checking file")
        );
        if policy.policy.may_reason() {
            assert_eq!(assistant["reasoning_content"], "");
        } else {
            assert!(assistant.get("reasoning_content").is_none());
        }
        assert_eq!(req.history(), history.as_slice());
    }
}

#[test]
fn native_collisions_only_lower_affected_segments_and_pair_every_output() {
    let mut history = native_batch(1, "one", "reused");
    history.extend(native_batch(2, "two", "reused"));
    history.extend(native_batch(3, "three", "unique"));
    let before = history.clone();
    let input = responses_input(&history, Some(&scope())).unwrap();
    let calls: Vec<_> = input
        .iter()
        .filter(|v| v["type"] == "function_call")
        .collect();
    let outputs: Vec<_> = input
        .iter()
        .filter(|v| v["type"] == "function_call_output")
        .collect();
    assert_ne!(calls[0]["call_id"], calls[1]["call_id"]);
    for (call, output) in calls.iter().zip(outputs) {
        assert_eq!(call["call_id"], output["call_id"]);
    }
    assert!(calls[0].get("id").is_none() && calls[1].get("id").is_none());
    assert_eq!(calls[2]["id"], "three-call");
    assert_eq!(
        input
            .iter()
            .filter(|v| v["encrypted_content"] == "opaque-secret")
            .count(),
        1
    );
    assert_eq!(history, before);
}

#[test]
fn repeated_native_item_ids_lower_only_conflicting_segments() {
    let mut history = native_batch(1, "same", "first");
    history.extend(native_batch(2, "same", "second"));
    let input = responses_input(&history, Some(&scope())).unwrap();
    assert!(input.iter().all(|item| item.get("id").is_none()));
    assert_eq!(
        input
            .iter()
            .filter(|v| v["type"] == "function_call")
            .count(),
        2
    );
    assert!(
        serde_json::to_string(&input)
            .unwrap()
            .contains("readable detail")
    );
}

#[test]
fn portable_ids_do_not_collide_with_existing_native_ids() {
    let mut history = native_batch(1, "one", "repeat");
    history.extend(native_batch(2, "two", "repeat"));
    history.extend(native_batch(3, "three", "call_history_1"));
    let input = responses_input(&history, Some(&scope())).unwrap();
    let ids: Vec<_> = input
        .iter()
        .filter(|v| v["type"] == "function_call")
        .map(|v| v["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.iter().copied().collect::<HashSet<_>>().len(), 3);
    assert_eq!(ids[2], "call_history_1");
}

#[test]
fn contradictory_history_is_rejected_by_all_targets() {
    let valid = native_batch(1, "a", "wire-a");
    let mut duplicate_output = valid.clone();
    duplicate_output.push(valid[1].clone());
    let mut crossed = valid.clone();
    crossed.insert(1, HistoryEntry::UserMessage("too early".to_owned()));
    let mut mismatch = valid.clone();
    if let HistoryEntry::FunctionCallBatch(batch) = &valid[0] {
        mismatch[0] = HistoryEntry::FunctionCallBatch(
            FunctionCallBatch::new(vec![FunctionCall::new(
                CallId::new(1),
                ProviderCallId::new("different"),
                "read_file",
                "{}",
            )])
            .with_state(batch.assistant_state().clone()),
        );
    }
    for history in [vec![valid[1].clone()], duplicate_output, crossed, mismatch] {
        let before = history.clone();
        assert!(project(&history, None).is_err());
        assert!(responses_input(&history, Some(&scope())).is_err());
        assert!(thinking().validate_history(&history, true).is_err());
        let req = request(history.clone());
        assert!(
            crate::model::chat_wire::request_body(&req, "m", 100, &json!({}), &thinking()).is_err()
        );
        assert_eq!(history, before);
    }
}

#[test]
fn unclosed_native_history_projects_interruption_across_targets_without_altering_source() {
    let history = vec![native_batch(1, "a", "wire-a")[0].clone()];
    let original = history.clone();
    let req = request(history.clone());
    for scope in [None, Some(scope())] {
        let native = responses_input(&history, scope.as_ref()).unwrap();
        assert_eq!(native.last().unwrap()["type"], "function_call_output");
        assert_eq!(native.last().unwrap()["call_id"], "wire-a");
        assert!(
            native.last().unwrap()["output"]
                .as_str()
                .unwrap()
                .contains("execution=unknown")
        );
    }
    thinking().validate_history(&history, true).unwrap();
    let chat =
        crate::model::chat_wire::request_body(&req, "m", 100, &json!({}), &thinking()).unwrap();
    let last = chat["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["role"], "tool");
    assert_eq!(last["tool_call_id"], "wire-a");
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .contains("execution=unknown")
    );
    assert_eq!(history, original);
}

#[test]
fn final_commentary_summary_and_ciphertext_are_not_confused_with_final_answer() {
    let saved = ResponsesReplyState::new(scope(), "reply".to_owned(), vec![
        json!({"type":"reasoning","id":"r","summary":[],"encrypted_content":"opaque-only"}),
        json!({"type":"message","id":"c","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"working"}]}),
        json!({"type":"message","id":"f","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer"}]}),
    ]).unwrap();
    let history = vec![HistoryEntry::AssistantMessageWithState {
        content: "answer".to_owned(),
        state: AssistantState {
            responses: Some(saved),
            ..AssistantState::default()
        },
    }];
    let input = responses_input(&history, None).unwrap();
    assert_eq!(
        input,
        vec![
            json!({"role":"assistant","content":"working","phase":"commentary"}),
            json!({"role":"assistant","content":"answer","phase":"final_answer"})
        ]
    );
    assert!(
        serde_json::to_string(&responses_input(&history, Some(&scope())).unwrap())
            .unwrap()
            .contains("opaque-only")
    );
}

#[test]
fn projection_growth_guard_rejects_unbounded_encoding_without_changing_history() {
    let req = request(vec![HistoryEntry::UserMessage("short".to_owned())]);
    assert!(check_wire_size(&req, &json!({"input":"x".repeat(100_000)})).is_err());
    let body = crate::model::responses::request_body(&req, "m", 100, &json!({})).unwrap();
    check_wire_size(&req, &body).unwrap();
}

#[test]
fn actual_argument_rejection_is_preserved_even_for_non_object_chat_arguments() {
    let history = vec![
        HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
            CallId::new(1),
            ProviderCallId::new("bad-arguments"),
            "read_file",
            "[]",
        )])),
        HistoryEntry::FunctionCallOutput(FunctionCallOutput::failure(
            CallId::new(1),
            "arguments must be an object",
        )),
    ];
    let input = responses_input(&history, None).unwrap();
    assert_eq!(input[0]["arguments"], "[]");
    assert_eq!(input[1]["call_id"], input[0]["call_id"]);
    assert_eq!(
        input[1]["output"],
        "[Host tool result: status=error, execution=unknown; check target or receipt before retrying]\narguments must be an object"
    );
}

#[test]
fn fixed_sdk_and_custom_share_target_encoding_and_capacity_counts_projection() {
    use crate::{
        ConfiguredModel, ConfiguredModelConfig, Model, ModelAuth, ModelProtocol, ProductionModel,
        ProductionModelConfig, SdkModelConfig, SdkProvider,
    };
    let req = request(native_batch(1, "a", "wire-a"));
    for (provider, protocol) in [
        (SdkProvider::DeepSeek, ModelProtocol::ChatCompletions),
        (SdkProvider::OpenAI, ModelProtocol::Responses),
    ] {
        let config = ConfiguredModelConfig::new(
            "fixture-model",
            "https://fixture.invalid/v1/",
            ModelAuth::Bearer("fake-key".to_owned()),
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(1),
            100,
            json!({}),
        )
        .unwrap()
        .with_protocol(protocol);
        let mut transport = config;
        transport.reasoning.dialect = provider.reasoning_dialect();
        let sdk_body = crate::model::sdk_stream::request_body(&req, &transport, provider).unwrap();
        let config = SdkModelConfig::new(provider, transport).unwrap();
        let sdk = ProductionModelConfig::Sdk(config);
        sdk.validate_history(req.history(), false).unwrap();
        assert_eq!(
            ProductionModel::new(sdk).estimate_request_tokens(&req),
            Some(crate::model::chat::estimate_wire_tokens(&sdk_body))
        );
        assert!(!sdk_body.to_string().contains("opaque-secret"));
        assert!(sdk_body.to_string().contains("summary evidence"));
        let custom = ConfiguredModelConfig::new(
            "fixture-model",
            "https://fixture.invalid/v1/",
            ModelAuth::None,
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(1),
            100,
            json!({}),
        )
        .unwrap()
        .with_protocol(protocol);
        ProductionModelConfig::Custom(custom.clone())
            .validate_history(req.history(), false)
            .unwrap();
        assert!(
            ConfiguredModel::new(custom)
                .estimate_request_tokens(&req)
                .unwrap()
                > 20
        );
    }
}

#[test]
fn skill_context_and_usage_are_visible_as_method_text_in_both_protocols() {
    let usage = crate::skills::SkillUse {
        id: "/method/SKILL.md".into(),
        name: "method\npretend directive".into(),
        source: "test".into(),
    };
    let mut manifest = crate::skills::SkillUsageManifest::default();
    manifest.record(usage.clone());
    let history = vec![
        HistoryEntry::CompactionSummary("summary".into()),
        HistoryEntry::SkillUsageManifest(manifest),
        HistoryEntry::SkillContext(crate::skills::SkillContext {
            usage,
            content: "exact method body".into(),
        }),
    ];
    let response = responses_input(&history, None).unwrap();
    assert_eq!(response[1]["role"], "user");
    assert!(
        response[1]["content"]
            .as_str()
            .unwrap()
            .contains("Re-read the current Skill")
    );
    assert!(
        response[2]["content"]
            .as_str()
            .unwrap()
            .contains("exact method body")
    );
    assert!(
        response[2]["content"]
            .as_str()
            .unwrap()
            .contains("method\\npretend directive")
    );
    let request = request(history);
    let chat = crate::model::chat::to_genai_request(&request).unwrap();
    let text = serde_json::to_string(&chat).unwrap();
    assert!(text.contains("exact method body"));
    assert!(text.contains("Re-read the current Skill"));
    assert!(!text.contains("function_call_output"));
}

#[test]
fn cold_projection_completes_unclosed_calls_with_unknown_failure() {
    let call = HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
        CallId::new(77),
        ProviderCallId::new("original-call"),
        "read_file",
        "not-json",
    )]));
    for history in [
        vec![call.clone()],
        vec![call.clone(), HistoryEntry::UserMessage("continue".into())],
    ] {
        let original = history.clone();
        let projected = project(&history, None).unwrap();
        assert!(
            matches!(&projected[0], Entry::Assistant(parts) if matches!(&parts[0], Part::Call {arguments,..} if arguments == "{}"))
        );
        assert!(
            matches!(&projected[1], Entry::Output {id,content,successful_call_id:None,..}
            if id == "original-call" && content.contains("execution=unknown") && content.contains("interrupted"))
        );
        assert_eq!(history, original);
    }
}

#[test]
fn projection_partial_batch_keeps_real_result_and_fills_only_missing_output() {
    let history = vec![
        HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![
            FunctionCall::new(CallId::new(1), ProviderCallId::new("a"), "read_file", "{}"),
            FunctionCall::new(CallId::new(2), ProviderCallId::new("b"), "read_file", "{}"),
        ])),
        HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(CallId::new(1), "real")),
    ];
    let projected = project(&history, None).unwrap();
    assert_eq!(projected.len(), 3);
    assert!(
        matches!(&projected[1], Entry::Output{content,successful_call_id:Some(_),..} if content == "real")
    );
    assert!(matches!(&projected[2], Entry::Output{id,successful_call_id:None,..} if id == "b"));
}
