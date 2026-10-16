//! Plaintext Chat reasoning policy and replay admission. No opaque state or budgets.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CallId, ConfiguredModelConfig, FunctionCall, FunctionCallBatch, ModelAuth, ModelRequest,
        ProviderCallId, ReasoningState,
    };
    #[test]
    fn old_history_and_incompatible_dialects_fail_without_fabricating_reasoning_and_capacity_counts_state()
     {
        let plain = HistoryEntry::AssistantMessage("old answer".to_owned());
        let call = FunctionCallBatch::new(vec![FunctionCall::new(
            CallId::new(1),
            ProviderCallId::new("provider"),
            "echo",
            "{}",
        )]);
        let options = ReasoningOptions {
            dialect: Some(ReasoningDialect::Deepseek),
            policy: ReasoningPolicy::Enabled {
                effort: Some("max".to_owned()),
            },
        };
        let error = options.validate_history(&[plain], true).unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::RequestRejected);
        assert_eq!(
            error.reason(),
            Some(crate::ModelErrorReason::MissingRequiredReasoning)
        );
        assert!(!error.is_retryable());
        let mimo = ReasoningOptions {
            dialect: Some(ReasoningDialect::Mimo),
            policy: ReasoningPolicy::Enabled { effort: None },
        };
        assert!(
            mimo.validate_history(&[HistoryEntry::FunctionCallBatch(call.clone())], true)
                .is_err()
        );
        let state = AssistantState {
            reasoning: Some(ReasoningState {
                dialect: ReasoningDialect::Mimo,
                content: "saved state".repeat(100),
            }),
            text: None,
            responses: None,
        };
        let saved = HistoryEntry::FunctionCallBatch(call.with_state(state.clone()));
        assert!(
            mimo.validate_history(std::slice::from_ref(&saved), true)
                .is_ok()
        );
        assert!(
            ReasoningOptions {
                dialect: Some(ReasoningDialect::Mimo),
                policy: ReasoningPolicy::Off
            }
            .validate_history(std::slice::from_ref(&saved), true)
            .is_ok()
        );
        assert_eq!(
            options
                .validate_history(std::slice::from_ref(&saved), true)
                .unwrap_err()
                .reason(),
            Some(crate::ModelErrorReason::ReasoningDialectMismatch)
        );
        assert!(
            ReasoningOptions::default()
                .validate_history(std::slice::from_ref(&saved), true)
                .is_err()
        );
        let with = ModelRequest::new("instructions".to_owned(), vec![saved], Vec::new());
        let without = ModelRequest::new("instructions".to_owned(), Vec::new(), Vec::new());
        assert!(with.encoded_size_bytes() > without.encoded_size_bytes() + 1000);
        assert!(
            super::super::chat::estimate_request_tokens(&with)
                > super::super::chat::estimate_request_tokens(&without) + 100
        );
    }
    #[test]
    fn policy_replaces_old_disabled_parameters_and_mimo_rejects_fake_levels() {
        let mut body =
            json!({"thinking":{"type":"disabled"},"reasoning_effort":"none","model":"m"});
        let options = ReasoningOptions {
            dialect: Some(ReasoningDialect::Deepseek),
            policy: ReasoningPolicy::Enabled {
                effort: Some("low".to_owned()),
            },
        };
        options.apply_body(&mut body);
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["reasoning_effort"], "low");
        let defaults = ReasoningOptions {
            dialect: options.dialect,
            policy: ReasoningPolicy::ServiceDefault,
        };
        defaults.apply_body(&mut body);
        assert!(body.get("thinking").is_none() && body.get("reasoning_effort").is_none());
        assert!(
            ReasoningOptions {
                dialect: Some(ReasoningDialect::Mimo),
                policy: ReasoningPolicy::Enabled {
                    effort: Some("low".to_owned())
                }
            }
            .validate()
            .is_err()
        );
    }
    #[tokio::test]
    async fn custom_sse_reasoning_fragments_and_sdk_compatible_replay_keep_complete_batch() {
        use super::super::configured::wire_tests::{mock, sse};
        let body = sse(
            json!({"choices":[{"index":0,"delta":{"reasoning_content":"first ","tool_calls":[{"index":0,"id":"a","type":"function","function":{"name":"echo","arguments":"{"}},{"index":1,"id":"b","type":"function","function":{"name":"echo","arguments":"{}"}}]},"finish_reason":null}]}),
        ) + &sse(
            json!({"choices":[{"index":0,"delta":{"reasoning_content":"second","content":"calling tools","tool_calls":[{"index":0,"function":{"arguments":"}"}}]},"finish_reason":"tool_calls"}]}),
        ) + "data: [DONE]\n\n";
        let (url, worker) = mock(body, 200);
        let transport = ConfiguredModelConfig::new(
            "model",
            url,
            ModelAuth::None,
            std::time::Duration::from_secs(2),
            std::time::Duration::from_secs(3),
            512,
            json!({"thinking":{"type":"disabled"}}),
        )
        .unwrap()
        .with_reasoning(ReasoningOptions {
            dialect: Some(ReasoningDialect::Mimo),
            policy: ReasoningPolicy::Enabled { effort: None },
        })
        .unwrap();
        let mut model = crate::ConfiguredModel::new(transport);
        use crate::Model;
        let response = model
            .sample(ModelRequest::new(
                "instructions".to_owned(),
                vec![HistoryEntry::UserMessage("question".to_owned())],
                Vec::new(),
            ))
            .await
            .unwrap();
        let (reply, state) = response.into_assistant_parts();
        assert_eq!(state.reasoning.unwrap().content, "first second");
        assert_eq!(state.text.as_deref(), Some("calling tools"));
        let crate::ModelResponse::ToolCalls(batch) = reply else {
            panic!("tool batch")
        };
        assert_eq!(batch.len(), 2);
        let (_, body) = worker.join().unwrap();
        assert_eq!(body["thinking"]["type"], "enabled");
    }
}
use crate::{AssistantState, HistoryEntry, ModelError, ModelErrorKind, ReasoningDialect};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReasoningDeclaration {
    pub dialect: ReasoningDialect,
    #[serde(default)]
    pub supported_levels: Vec<String>,
}
impl ReasoningDeclaration {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.dialect == ReasoningDialect::Mimo && !self.supported_levels.is_empty() {
            return Err("MiMo reasoning is a toggle, not effort levels");
        }
        let mut seen = std::collections::HashSet::new();
        if self
            .supported_levels
            .iter()
            .any(|level| !matches!(level.as_str(), "low" | "high" | "max") || !seen.insert(level))
        {
            return Err(
                "custom DeepSeek-compatible declaration supports distinct low/high/max levels only",
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReasoningPolicy {
    #[default]
    Off,
    ServiceDefault,
    Enabled {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
}
impl ReasoningPolicy {
    pub fn may_reason(&self) -> bool {
        !matches!(self, Self::Off)
    }
    pub fn effort(&self) -> Option<&str> {
        match self {
            Self::Enabled { effort } => effort.as_deref(),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReasoningOptions {
    pub dialect: Option<ReasoningDialect>,
    pub policy: ReasoningPolicy,
}
impl ReasoningOptions {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.policy.may_reason() && self.dialect.is_none() {
            return Err("custom Chat reasoning requires an explicit dialect declaration");
        }
        if let Some(effort) = self.policy.effort()
            && (self.dialect != Some(ReasoningDialect::Deepseek)
                || !matches!(effort, "low" | "high" | "max"))
        {
            return Err("only DeepSeek low/high/max effort is supported; MiMo is a toggle");
        }
        Ok(())
    }
    pub fn apply_body(&self, body: &mut Value) {
        if self.dialect.is_none() {
            return;
        }
        let object = body.as_object_mut().expect("request body");
        object.remove("thinking");
        object.remove("reasoning_effort");
        match &self.policy {
            ReasoningPolicy::Off => {
                object.insert("thinking".to_owned(), json!({"type":"disabled"}));
            }
            ReasoningPolicy::ServiceDefault => {}
            ReasoningPolicy::Enabled { effort } => {
                object.insert("thinking".to_owned(), json!({"type":"enabled"}));
                if let Some(effort) = effort {
                    object.insert("reasoning_effort".to_owned(), json!(effort));
                }
            }
        }
    }
    pub fn validate_history(
        &self,
        history: &[HistoryEntry],
        has_tools: bool,
    ) -> Result<(), ModelError> {
        for entry in history {
            if entry
                .assistant_state()
                .is_some_and(|state| state.responses.is_some())
            {
                return Err(replay_error(
                    crate::ModelErrorReason::ResponsesHistoryUnsupported,
                    "this backend cannot replay ordered Responses state; use an explicitly compatible backend or a new Thread",
                ));
            }
            if let Some(reasoning) = entry
                .assistant_state()
                .and_then(|state| state.reasoning.as_ref())
                && Some(reasoning.dialect) != self.dialect
            {
                return Err(replay_error(
                    crate::ModelErrorReason::ReasoningDialectMismatch,
                    "saved reasoning dialect is incompatible; select a compatible Chat model or start a new Thread",
                ));
            }
            if self.policy.may_reason() && has_tools {
                let requires = matches!(entry, HistoryEntry::FunctionCallBatch(_))
                    || (self.dialect == Some(ReasoningDialect::Deepseek)
                        && matches!(
                            entry,
                            HistoryEntry::AssistantMessage(_)
                                | HistoryEntry::AssistantMessageWithState { .. }
                        ));
                if requires
                    && entry
                        .assistant_state()
                        .and_then(|state| state.reasoning.as_ref())
                        .is_none()
                {
                    return Err(replay_error(
                        crate::ModelErrorReason::MissingRequiredReasoning,
                        "old assistant history lacks reasoning; cannot fabricate it, start a new Thread before enabling thinking",
                    ));
                }
            }
        }
        Ok(())
    }
    pub fn validate_received(
        &self,
        state: &AssistantState,
        requested_tools: bool,
        returned_tools: bool,
    ) -> Result<(), ModelError> {
        if state.responses.is_some() {
            return Err(received_error(
                "this backend cannot accept ordered Responses state",
            ));
        }
        if state.reasoning.is_some() && self.dialect.is_none() {
            return Err(received_error("received undeclared custom reasoning state"));
        }
        if self.policy.may_reason()
            && ((self.dialect == Some(ReasoningDialect::Deepseek) && requested_tools)
                || (self.dialect == Some(ReasoningDialect::Mimo) && returned_tools))
            && state.reasoning.is_none()
        {
            return Err(received_error(
                "reasoning field required for continuation is missing; no assistant/tool batch accepted",
            ));
        }
        Ok(())
    }
}
fn replay_error(reason: crate::ModelErrorReason, message: &'static str) -> ModelError {
    ModelError::with_reason(ModelErrorKind::RequestRejected, reason, message)
}
fn received_error(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        crate::ModelErrorReason::ProviderResponseParse,
        message,
    )
}
