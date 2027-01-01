//! Isolated, bounded model checks. They never bind a repository or persist a Thread.

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    fn snapshot(url: &str) -> ModelSnapshot {
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["strata"]["base_url"] = json!(url);
        let model = crate::app_config::AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("strata"))
            .unwrap();
        ModelSnapshot::prepare(model).unwrap()
    }
    fn server(
        responses: Vec<String>,
        wait: Duration,
    ) -> (String, std::thread::JoinHandle<Vec<serde_json::Value>>) {
        server_with_type(responses, wait, "text/event-stream")
    }
    fn server_with_type(
        responses: Vec<String>,
        wait: Duration,
        content_type: &'static str,
    ) -> (String, std::thread::JoinHandle<Vec<serde_json::Value>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for response in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut buffer = [0u8; 4096];
                let body_start;
                let length;
                loop {
                    let count = stream.read(&mut buffer).unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&buffer[..count]);
                    if let Some(offset) = bytes.windows(4).position(|value| value == b"\r\n\r\n") {
                        body_start = offset + 4;
                        let headers = String::from_utf8_lossy(&bytes[..offset]);
                        length = headers
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap();
                        break;
                    }
                }
                while bytes.len() < body_start + length {
                    let count = stream.read(&mut buffer).unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&buffer[..count]);
                }
                requests
                    .push(serde_json::from_slice(&bytes[body_start..body_start + length]).unwrap());
                std::thread::sleep(wait);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    response.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(response.as_bytes());
            }
            requests
        });
        (url, handle)
    }
    fn answer(text: &str) -> String {
        format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":"stop"}]})
        )
    }
    #[tokio::test]
    async fn probe_question_and_tool_roundtrip_use_the_real_wire_without_research_tools() {
        let (url, handle) = server(vec![answer("The answer is **391**.")], Duration::ZERO);
        assert!(
            run(snapshot(&url), ProbeKind::Text, TurnCancellation::new())
                .await
                .is_ok()
        );
        let requests = handle.join().unwrap();
        assert!(
            requests[0]
                .get("tools")
                .is_none_or(|tools| tools.as_array().is_some_and(|tools| tools.is_empty()))
        );
        let tool = format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"probe-call","type":"function","function":{"name":"probe_echo","arguments":"{\"value\":\"probe-ok\"}"}}]},"finish_reason":"tool_calls"}]})
        );
        let (url, server) = server(vec![tool, answer("probe-ok")], Duration::ZERO);
        assert!(
            run(snapshot(&url), ProbeKind::Tools, TurnCancellation::new())
                .await
                .is_ok()
        );
        let requests = server.join().unwrap();
        assert_eq!(requests[0]["tools"].as_array().unwrap().len(), 1);
        assert_eq!(requests[0]["tools"][0]["function"]["name"], "probe_echo");
        assert!(
            requests[1]["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|message| message["role"] == "tool" && message["content"] == "probe-ok")
        );
    }
    #[tokio::test]
    async fn draft_http_failure_keeps_status_and_does_not_expose_body_or_guess_model_missing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = [0u8; 4096];
            let bytes_read = stream.read(&mut request).unwrap();
            assert!(
                bytes_read > 0,
                "probe must send a request before the server replies"
            );
            let body = r#"{"error":{"message":"fake-key private prompt https://user:secret@example.test/?token=hidden"}}"#;
            let reply = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let rendered = run(snapshot(&url), ProbeKind::Text, TurnCancellation::new())
            .await
            .unwrap_err();
        let rendered = clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(&rendered);
        server.join().unwrap();
        assert!(rendered.contains("连接测试失败"), "{rendered}");
        assert!(rendered.contains("HTTP 404"), "{rendered}");
        assert!(rendered.contains("模型 ID"));
        for secret in [
            "fake-key",
            "private prompt",
            "secret",
            "hidden",
            "example.test",
        ] {
            assert!(!rendered.contains(secret), "{rendered}");
        }
    }
    #[tokio::test]
    async fn probe_cancellation_and_outer_deadline_discard_delayed_wire_answers() {
        assert_eq!(PROBE_DEADLINE, Duration::from_secs(180));
        for cancel in [true, false] {
            let (url, server) = server(vec![answer("391")], Duration::from_millis(180));
            let cancellation = TurnCancellation::new();
            if cancel {
                let token = cancellation.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    token.cancel();
                });
            }
            let result = run_with_deadline(
                snapshot(&url),
                ProbeKind::Text,
                cancellation,
                if cancel {
                    Duration::from_secs(2)
                } else {
                    Duration::from_millis(60)
                },
            )
            .await
            .unwrap_err();
            let result = clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&result);
            assert!(
                result.contains(if cancel { "取消" } else { "超时" }),
                "{result}"
            );
            assert!(result.contains("未确认"));
            server.join().unwrap();
        }
    }

    #[tokio::test]
    async fn sdk_api_and_token_plan_probes_keep_cancellation_and_outer_deadline() {
        use clew::{
            ConfiguredModelConfig, ModelAuth, ProductionModelConfig, SdkModelConfig, SdkProvider,
        };
        for provider in [SdkProvider::MimoApi, SdkProvider::MimoTokenPlan] {
            for cancel in [true, false] {
                let body = format!(
                    "data: {}\n\ndata: [DONE]\n\n",
                    json!({"model":"mimo-fixture","choices":[{"index":0,"delta":{"role":"assistant","content":"391"},"finish_reason":"stop"}]})
                );
                let (url, handle) =
                    server_with_type(vec![body], Duration::from_millis(180), "text/event-stream");
                let mut selected = snapshot(&url);
                selected.config = ProductionModelConfig::Sdk(
                    SdkModelConfig::new(
                        provider,
                        ConfiguredModelConfig::new(
                            "mimo-fixture",
                            url,
                            ModelAuth::Bearer("fake-sdk-key".to_owned()),
                            Duration::from_secs(2),
                            Duration::from_secs(3),
                            512,
                            json!({}),
                        )
                        .unwrap(),
                    )
                    .unwrap(),
                );
                let cancellation = TurnCancellation::new();
                if cancel {
                    let token = cancellation.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(60)).await;
                        token.cancel();
                    });
                }
                let result = run_with_deadline(
                    selected,
                    ProbeKind::Text,
                    cancellation,
                    if cancel {
                        Duration::from_secs(2)
                    } else {
                        Duration::from_millis(60)
                    },
                )
                .await
                .unwrap_err();
                let result = clew::i18n::LocaleSnapshot::new("zh-Hans")
                    .unwrap()
                    .text(&result);
                assert!(result.contains(if cancel { "取消" } else { "超时" }));
                handle.join().unwrap();
            }
        }
    }
}

use crate::access_diagnostics::RequestFailure;
use crate::model_runtime::ModelSnapshot;
use clew::i18n::{Message, Text, messages};
use clew::{
    Agent, AgentLimits, ModelRequestTiming, ProductionModel, SessionIdentity, TokenContextPolicy,
    ToolExecutor, ToolJob, ToolResult, ToolSpec, TurnCancellation, TurnError,
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProbeKind {
    Text,
    Tools,
}
impl ProbeKind {
    pub fn message(self) -> Message {
        match self {
            Self::Text => messages::diagnostics_probe_text(),
            Self::Tools => messages::diagnostics_probe_tools(),
        }
    }
}

struct ProbeTools {
    enabled: bool,
    called: Arc<AtomicBool>,
}
impl ToolExecutor for ProbeTools {
    fn specifications(&self) -> Vec<ToolSpec> {
        if !self.enabled {
            return Vec::new();
        }
        vec![ToolSpec::new(
            "probe_echo",
            "A bounded model compatibility check; return the exact value probe-ok.",
            json!({"type":"object","properties":{"value":{"type":"string","enum":["probe-ok"]}},"required":["value"],"additionalProperties":false}),
        )]
    }
    fn prepare(&mut self, name: &str, arguments: &str) -> ToolJob {
        let valid = self.enabled
            && name == "probe_echo"
            && arguments.len() <= 128
            && serde_json::from_str::<serde_json::Value>(arguments).ok()
                == Some(json!({"value":"probe-ok"}));
        let called = self.called.clone();
        Box::new(move |_| {
            if valid {
                called.store(true, Ordering::SeqCst);
                ToolResult::success("probe-ok")
            } else {
                ToolResult::failure("ProbeArgumentsRejected")
            }
        })
    }
}

pub(crate) async fn run(
    snapshot: ModelSnapshot,
    kind: ProbeKind,
    cancellation: TurnCancellation,
) -> Result<Text, Text> {
    run_with_deadline(snapshot, kind, cancellation, PROBE_DEADLINE).await
}

/// The Desktop confirms the exact saved endpoint before invoking this
/// isolated probe. Preserve the existing test/model logic, but never redirect.
pub(crate) async fn run_desktop(
    snapshot: ModelSnapshot,
    kind: ProbeKind,
    cancellation: TurnCancellation,
) -> Result<Text, RequestFailure> {
    run_with_transport(snapshot, kind, cancellation, PROBE_DEADLINE, true).await
}

const PROBE_DEADLINE: Duration = Duration::from_secs(180);

async fn run_with_deadline(
    snapshot: ModelSnapshot,
    kind: ProbeKind,
    cancellation: TurnCancellation,
    deadline: Duration,
) -> Result<Text, Text> {
    run_with_transport(snapshot, kind, cancellation, deadline, false)
        .await
        .map_err(|error| error.text)
}

async fn run_with_transport(
    snapshot: ModelSnapshot,
    kind: ProbeKind,
    cancellation: TurnCancellation,
    deadline: Duration,
    desktop: bool,
) -> Result<Text, RequestFailure> {
    let called = Arc::new(AtomicBool::new(false));
    let access_context = crate::access_diagnostics::AccessContext::from_model(&snapshot.model);
    let limits = AgentLimits::new(1, crate::REQUEST_SIZE_SAFETY_LIMIT_BYTES)
        .expect("positive probe limits")
        .with_token_context(
            TokenContextPolicy::new(
                snapshot.model.context_window_tokens,
                snapshot.model.output_reserve_tokens,
                snapshot.model.compact_threshold_tokens,
            )
            .map_err(|_| messages::diagnostics_probe_capacity_invalid())?,
        );
    let identity = SessionIdentity::new(
        crate::new_runtime_id("probe"),
        crate::new_runtime_id("probe-session"),
    )
    .expect("generated probe identity");
    let model = if desktop {
        ProductionModel::new_desktop_probe(snapshot.config)
    } else {
        ProductionModel::new(snapshot.config)
    };
    let mut agent = Agent::with_tool_executor(
        model,
        ProbeTools {
            enabled: kind == ProbeKind::Tools,
            called: called.clone(),
        },
        limits,
        identity,
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(5), PROBE_DEADLINE).expect("bounded timing"),
    );
    let question = match kind {
        ProbeKind::Text => "这是连接测试。不调用工具，只输出17乘23的结果。",
        ProbeKind::Tools => {
            "这是工具兼容测试。必须调用probe_echo，参数value必须为probe-ok。收到工具输出后再回答probe-ok；不要读取代码库。"
        }
    };
    let result = match tokio::time::timeout(
        deadline,
        agent.run_turn_with_cancellation(question, &cancellation),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => {
            cancellation.cancel();
            return Err(RequestFailure::new(
                messages::diagnostics_probe_timeout(),
                "model_access_timeout",
            ));
        }
    };
    match result {
        Ok(answer) => {
            let passed = match kind {
                ProbeKind::Text => text_probe_passed(answer.content()),
                ProbeKind::Tools => {
                    called.load(Ordering::SeqCst) && answer.content().contains("probe-ok")
                }
            };
            if passed {
                Ok(messages::diagnostics_probe_pass(kind.message()).into())
            } else {
                Err(RequestFailure::new(
                    messages::diagnostics_probe_mismatch(kind.message()),
                    "model_access_probe_mismatch",
                ))
            }
        }
        Err(TurnError::Cancelled) => Err(RequestFailure::new(
            messages::diagnostics_probe_cancelled(),
            "model_access_cancelled",
        )),
        Err(TurnError::Model {
            kind,
            reason,
            facts,
            ..
        }) => Err(RequestFailure::model(
            crate::access_diagnostics::failure_message_with_reason(
                kind,
                reason,
                facts,
                access_context,
                crate::access_diagnostics::Operation::DraftProbe,
            ),
            kind,
            facts,
        )),
        Err(
            TurnError::ContextTokenLimitExceeded { .. } | TurnError::ContextLimitExceeded { .. },
        ) => Err(messages::diagnostics_probe_capacity().into()),
        Err(_) => Err(messages::diagnostics_probe_failed().into()),
    }
}

fn text_probe_passed(answer: &str) -> bool {
    // Accept normal prose, punctuation and Markdown; not a digit sequence inside
    // another word/number. A period followed by a digit is a decimal, not prose.
    answer.match_indices("391").any(|(offset, token)| {
        let before = &answer[..offset];
        let after = &answer[offset + token.len()..];
        let left = before.chars().next_back();
        let right = after.chars().next();
        !left.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))
            && !right.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            && !(left == Some('.')
                && before[..before.len() - 1]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_digit()))
            && !(right == Some('.')
                && after[1..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit()))
    })
}

#[cfg(test)]
mod answer_tests {
    #[test]
    fn accepts_independent_answer_in_short_prose() {
        for answer in [
            "391",
            "391.",
            "The answer is **391**.",
            "17 × 23 = 391",
            "答案是391。",
        ] {
            assert!(super::text_probe_passed(answer), "{answer}");
        }
        for answer in [
            "1391",
            "3910",
            "x391",
            "391abc",
            "-391",
            "391.5",
            "1.391",
            "No answer",
        ] {
            assert!(!super::text_probe_passed(answer), "{answer}");
        }
    }
}
