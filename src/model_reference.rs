//! Plain schema and one in-process copy of the bundled models.dev reference.
//!
//! Applications own refresh, persisted caches, route-specific admission and
//! explicit profile overrides. The offline library reads the same bundled
//! facts, without loading any application state or making requests.

use crate::ImageInputFormats;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasoningCapability {
    pub supported: Option<bool>,
    #[serde(default)]
    pub toggle: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effort: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetRange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelsDevModel {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    pub text_input: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_input: Option<ImageInputFormats>,
    pub text_output: Option<bool>,
    pub tools: Option<bool>,
    pub reasoning: ReasoningCapability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ModelsDevSnapshot {
    pub version: u8,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub reviewed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_unix_seconds: Option<u64>,
    pub providers: BTreeMap<String, BTreeMap<String, ModelsDevModel>>,
}

pub fn bundled_snapshot() -> &'static ModelsDevSnapshot {
    static BUNDLED: OnceLock<ModelsDevSnapshot> = OnceLock::new();
    BUNDLED.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/models-dev-v2-snapshot.json"))
            .expect("bundled models.dev v2 snapshot must be valid JSON")
    })
}
