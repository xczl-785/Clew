//! Plaintext Chat reasoning configuration and strict response admission.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConfiguredModelConfig, ModelAuth, ModelRequest, ReasoningState};
    #[test]
    fn portable_history_accepts_missing_and_foreign_reasoning_without_mutating_facts() {
        let history = vec![
            HistoryEntry::AssistantMessage("old answer".to_owned()),
            HistoryEntry::AssistantMessageWithState {
                content: "answer".to_owned(),
                state: AssistantState {
                    reasoning: Some(ReasoningState {
                        dialect: ReasoningDialect::Mimo,
                        content: "saved state".repeat(100),
                    }),
                    ..AssistantState::default()
                },
            },
        ];
        let before = history.clone();
        for options in [
            ReasoningOptions::default(),
            ReasoningOptions {
                dialect: Some(ReasoningDialect::Deepseek),
                policy: ReasoningPolicy::Enabled { effort: None },
            },
        ] {
            options.validate_history(&history, true).unwrap();
        }
        assert_eq!(before, history);
        let with = ModelRequest::new("instructions".to_owned(), history, Vec::new());
        let without = ModelRequest::new("instructions".to_owned(), Vec::new(), Vec::new());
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
            .any(|level| !supports_effort(self.dialect, level) || !seen.insert(level))
        {
            return Err(
                "custom Chat reasoning declaration requires distinct supported effort levels",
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
    pub fn validate_responses(&self) -> Result<(), &'static str> {
        if self.dialect.is_some() {
            return Err("Responses does not use a Chat reasoning dialect");
        }
        if self.policy.effort().is_some_and(|effort| {
            !matches!(
                effort,
                "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
            )
        }) {
            return Err("unsupported Responses reasoning effort");
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.policy.may_reason() && self.dialect.is_none() {
            return Err("custom Chat reasoning requires an explicit dialect declaration");
        }
        if let Some(effort) = self.policy.effort()
            && self
                .dialect
                .is_none_or(|dialect| !supports_effort(dialect, effort))
        {
            return Err("unsupported Chat reasoning effort for this dialect");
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
                let kind = if self.dialect == Some(ReasoningDialect::Minimax) {
                    "adaptive"
                } else {
                    "enabled"
                };
                object.insert("thinking".to_owned(), json!({"type":kind}));
                if let Some(effort) = effort {
                    object.insert("reasoning_effort".to_owned(), json!(effort));
                }
            }
        }
        if self.dialect == Some(ReasoningDialect::Glm) {
            // Standard GLM API otherwise clears historical thinking by default.
            let thinking = object.entry("thinking").or_insert_with(|| json!({}));
            thinking["clear_thinking"] = json!(false);
        }
        if self.dialect == Some(ReasoningDialect::Minimax) {
            // Keep thinking in a separate factual field, never embedded in visible text.
            object.insert("reasoning_split".to_owned(), json!(true));
        }
    }
    pub fn validate_history(
        &self,
        history: &[HistoryEntry],
        _has_tools: bool,
    ) -> Result<(), ModelError> {
        super::history_projection::project(history, None).map(|_| ())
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
fn supports_effort(dialect: ReasoningDialect, effort: &str) -> bool {
    match dialect {
        ReasoningDialect::Deepseek | ReasoningDialect::Glm => {
            matches!(effort, "low" | "high" | "max")
        }
        ReasoningDialect::Minimax => matches!(effort, "low" | "medium" | "high" | "xhigh" | "max"),
        ReasoningDialect::Mimo => false,
    }
}

fn received_error(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        crate::ModelErrorReason::ProviderResponseParse,
        message,
    )
}

#[cfg(test)]
#[path = "glm_minimax_reasoning_tests.rs"]
mod glm_minimax_tests;
