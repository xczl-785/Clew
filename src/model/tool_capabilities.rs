//! Reviewed capability evidence for official Responses connection kinds.
//! The public model list does not negotiate additional_tools; unavailable or
//! absent evidence selects the ordinary complete-tool declaration route.

use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, Copy)]
pub(super) enum Connection {
    OpenAiSdk,
    ChatGptSiwc,
}

#[derive(Deserialize)]
struct RouteFacts {
    models: BTreeMap<String, ModelFacts>,
}

#[derive(Deserialize)]
struct ModelFacts {
    additional_tools: bool,
}

pub(super) fn supports_additional_tools(connection: Connection, model: &str) -> bool {
    static CATALOG: OnceLock<BTreeMap<String, RouteFacts>> = OnceLock::new();
    let routes = CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../assets/official-responses-capabilities.json"
        ))
        .expect("reviewed Responses capability catalog must be valid")
    });
    let key = match connection {
        Connection::OpenAiSdk => "openai_sdk",
        Connection::ChatGptSiwc => "chatgpt_siwc",
    };
    routes
        .get(key)
        .and_then(|route| route.models.get(model))
        .is_some_and(|facts| facts.additional_tools)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_exact_model_entries_are_kept_for_each_connection() {
        for connection in [Connection::OpenAiSdk, Connection::ChatGptSiwc] {
            for id in ["gpt-6.1-sol", "gpt-6.2-astra", "gpt-6.2-sol"] {
                assert!(supports_additional_tools(connection, id));
            }
            for id in ["GPT-6.2-SOL", "gpt-6.2-sol-proxy", "unverified-model"] {
                assert!(!supports_additional_tools(connection, id));
            }
        }
    }
}
