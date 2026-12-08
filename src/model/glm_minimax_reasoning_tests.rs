use super::*;
use crate::{ModelRequest, ReasoningState};

#[test]
fn glm_minimax_defaults_and_enabled_fields_match_native_thinking_semantics() {
    let mut glm = json!({"thinking":{"type":"disabled"},"reasoning_effort":"stale"});
    ReasoningOptions {
        dialect: Some(ReasoningDialect::Glm),
        policy: ReasoningPolicy::ServiceDefault,
    }
    .apply_body(&mut glm);
    assert_eq!(glm["thinking"], json!({"clear_thinking":false}));
    assert!(glm.get("reasoning_effort").is_none());
    for (dialect, kind, effort) in [
        (ReasoningDialect::Glm, "enabled", "low"),
        (ReasoningDialect::Minimax, "adaptive", "xhigh"),
    ] {
        let options = ReasoningOptions {
            dialect: Some(dialect),
            policy: ReasoningPolicy::Enabled {
                effort: Some(effort.into()),
            },
        };
        options.validate().unwrap();
        let mut body = json!({});
        options.apply_body(&mut body);
        assert_eq!(body["thinking"]["type"], kind);
        assert_eq!(body["reasoning_effort"], effort);
        if dialect == ReasoningDialect::Glm {
            assert_eq!(body["thinking"]["clear_thinking"], false);
        } else {
            assert_eq!(body["reasoning_split"], true);
        }
    }
    let mut minimax = json!({});
    ReasoningOptions {
        dialect: Some(ReasoningDialect::Minimax),
        policy: ReasoningPolicy::ServiceDefault,
    }
    .apply_body(&mut minimax);
    assert!(minimax.get("thinking").is_none());
    assert_eq!(minimax["reasoning_split"], true);
}

#[test]
fn glm_minimax_replay_keeps_exact_reasoning_even_without_tools_or_with_thinking_off() {
    for dialect in [ReasoningDialect::Glm, ReasoningDialect::Minimax] {
        for policy in [ReasoningPolicy::ServiceDefault, ReasoningPolicy::Off] {
            let state = AssistantState {
                reasoning: Some(ReasoningState {
                    dialect,
                    content: "  first\nsecond  ".into(),
                }),
                ..Default::default()
            };
            let restored = serde_json::from_value(serde_json::to_value(state).unwrap()).unwrap();
            let request = ModelRequest::new(
                "policy".into(),
                vec![
                    HistoryEntry::AssistantMessageWithState {
                        content: "prior answer".into(),
                        state: restored,
                    },
                    HistoryEntry::UserMessage("next question".into()),
                ],
                vec![],
            );
            let before = request.history().to_vec();
            let body = super::super::chat_wire::request_body(
                &request,
                "model",
                512,
                &json!({}),
                &ReasoningOptions {
                    dialect: Some(dialect),
                    policy,
                },
            )
            .unwrap();
            assert_eq!(
                body["messages"][1]["reasoning_content"],
                "  first\nsecond  "
            );
            assert_eq!(body["messages"][1]["content"], "prior answer");
            assert_eq!(body["messages"][2]["role"], "user");
            assert_eq!(request.history(), before);
        }
    }
}

#[test]
fn glm_minimax_effort_validation_is_dialect_specific() {
    for (dialect, levels) in [
        (ReasoningDialect::Glm, vec!["low", "high", "max"]),
        (
            ReasoningDialect::Minimax,
            vec!["low", "medium", "high", "xhigh", "max"],
        ),
    ] {
        ReasoningDeclaration {
            dialect,
            supported_levels: levels.iter().map(|s| s.to_string()).collect(),
        }
        .validate()
        .unwrap();
        for level in levels {
            ReasoningOptions {
                dialect: Some(dialect),
                policy: ReasoningPolicy::Enabled {
                    effort: Some(level.into()),
                },
            }
            .validate()
            .unwrap();
        }
        assert!(
            ReasoningOptions {
                dialect: Some(dialect),
                policy: ReasoningPolicy::Enabled {
                    effort: Some("none".into())
                }
            }
            .validate()
            .is_err()
        );
    }
}

#[tokio::test]
async fn glm_minimax_shared_sdk_stream_keeps_full_reasoning_and_complete_tool_batch() {
    use super::super::chat_wire::{StreamContract, read_stream};
    use super::super::configured::wire_tests::{mock, sse};
    for dialect in [ReasoningDialect::Glm, ReasoningDialect::Minimax] {
        let options = ReasoningOptions {
            dialect: Some(dialect),
            policy: ReasoningPolicy::ServiceDefault,
        };
        let wire = sse(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","reasoning_content":"  first\n","tool_calls":[
                {"index":0,"id":"a","type":"function","function":{"name":"echo","arguments":"{"}},
                {"index":1,"id":"b","type":"function","function":{"name":"echo","arguments":"{}"}}
            ]}}]}),
        ) + &sse(
            json!({"choices":[{"index":0,"delta":{"reasoning_content":"second  ","content":"calling","tool_calls":[{"index":0,"function":{"arguments":"}"}}]},"finish_reason":"tool_calls"}]}),
        );
        for terminal in [true, false] {
            let body = if terminal {
                format!("{wire}data: [DONE]\n\n")
            } else {
                wire.clone()
            };
            let (url, worker) = mock(body, 200);
            let response = reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .post(&url)
                .json(&json!({}))
                .send()
                .await
                .unwrap();
            let sample = read_stream(
                response,
                &options,
                true,
                StreamContract::SdkStrict,
                &mut super::super::IgnoreModelContent,
            )
            .await;
            worker.join().unwrap();
            if !terminal {
                assert!(sample.is_err());
                continue;
            }
            let (reply, _) = sample.unwrap().into_parts();
            let (reply, state) = reply.into_assistant_parts();
            let reasoning = state.reasoning.as_ref().unwrap();
            assert_eq!(reasoning.dialect, dialect);
            assert_eq!(reasoning.content, "  first\nsecond  ");
            assert_eq!(state.text.as_deref(), Some("calling"));
            let crate::ModelResponse::ToolCalls(calls) = reply else {
                panic!("complete batch")
            };
            assert_eq!(calls.len(), 2);
            assert_eq!(calls.intents()[0].provider_call_id().as_str(), "a");
            assert_eq!(calls.intents()[1].provider_call_id().as_str(), "b");
            assert_eq!(
                serde_json::from_value::<AssistantState>(serde_json::to_value(&state).unwrap())
                    .unwrap(),
                state
            );
        }
    }
}

#[test]
fn glm_minimax_do_not_invent_missing_historical_reasoning() {
    let request = ModelRequest::new(
        "policy".into(),
        vec![HistoryEntry::AssistantMessage("old answer".into())],
        vec![],
    );
    for dialect in [ReasoningDialect::Glm, ReasoningDialect::Minimax] {
        let options = ReasoningOptions {
            dialect: Some(dialect),
            policy: ReasoningPolicy::Off,
        };
        let body =
            super::super::chat_wire::request_body(&request, "model", 512, &json!({}), &options)
                .unwrap();
        assert!(body["messages"][1].get("reasoning_content").is_none());
        let mut fields = json!({});
        options.apply_body(&mut fields);
        assert_eq!(fields["thinking"]["type"], "disabled");
        if dialect == ReasoningDialect::Glm {
            assert_eq!(fields["thinking"]["clear_thinking"], false);
        } else {
            assert_eq!(fields["reasoning_split"], true);
        }
    }
}
