//! Shared model evidence and catalog records; no discovery, reference or budget policy.
use clew::i18n::{Message, Text, messages};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CapabilityMetadata {
    pub levels: Vec<String>,
    pub default_level: Option<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Support {
    Supported,
    Unsupported,
    #[default]
    Unknown,
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Evidence {
    pub state: Support,
    pub source: String,
    /// Structured provenance for newly collected facts. Old caches retain their raw source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<EvidenceOrigin>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum EvidenceOrigin {
    Catalog { path: String, valid: bool },
    OfficialReference { url: String, reviewed: String },
    SiwcProtocol,
    SiwcReasoning,
}
impl EvidenceOrigin {
    pub fn message(&self) -> Message {
        match self {
            Self::Catalog { path, valid: true } => messages::catalog_source_catalog(path),
            Self::Catalog { path, valid: false } => messages::catalog_source_catalog_invalid(path),
            Self::OfficialReference { url, reviewed } => {
                messages::catalog_source_official(reviewed, url)
            }
            Self::SiwcProtocol => messages::catalog_source_siwc_protocol(),
            Self::SiwcReasoning => messages::catalog_source_siwc_reasoning(),
        }
    }
}
impl Evidence {
    pub fn new(state: Support, source: impl Into<String>) -> Self {
        Self {
            state,
            source: source.into(),
            origin: None,
        }
    }
    pub fn with_origin(mut self, origin: EvidenceOrigin) -> Self {
        self.origin = Some(origin);
        self
    }
    pub fn source_message(&self) -> Text {
        self.origin.as_ref().map_or_else(
            || self.source.clone().into(),
            |origin| origin.message().into(),
        )
    }
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct AnthropicThinkingModes {
    pub adaptive: Option<bool>,
    pub enabled: Option<bool>,
    pub disabled: Option<bool>,
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct ModelMetadata {
    pub text_input: Evidence,
    /// Only an actual input-modalities field, not inferred from the model name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_input: Option<clew::ImageInputFormats>,
    pub text_output: Evidence,
    pub tools: Evidence,
    pub thinking: Evidence,
    pub chat: Evidence,
    pub responses: Evidence,
    pub gemini: Evidence,
    pub anthropic: Evidence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anthropic_thinking_modes: Option<AnthropicThinkingModes>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CatalogField {
    Context,
    Output,
    InputModalities,
    OutputModalities,
    DisplayName,
    Name,
    EffortLevels,
    EffortDefault,
}
impl CatalogField {
    pub fn label_message(self) -> Message {
        match self {
            Self::Context => messages::catalog_field_context(),
            Self::Output => messages::catalog_field_output(),
            Self::InputModalities => messages::catalog_field_input_modalities(),
            Self::OutputModalities => messages::catalog_field_output_modalities(),
            Self::DisplayName => messages::catalog_field_display_name(),
            Self::Name => messages::catalog_field_name(),
            Self::EffortLevels => messages::catalog_field_effort_levels(),
            Self::EffortDefault => messages::catalog_field_effort_default(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FieldIssueKind {
    Invalid,
    Conflict,
    InsufficientCapacity,
    ReferenceDifference,
    Unverifiable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FieldIssue {
    pub field: CatalogField,
    pub kind: FieldIssueKind,
}
pub(crate) const MAX_FIELD_ISSUES: usize = 18;
pub(crate) const MAX_PROJECTED_FIELD_ISSUES: usize = 26;
impl FieldIssue {
    pub fn summary_message(self) -> Message {
        let reason = match self.kind {
            FieldIssueKind::Invalid => messages::catalog_issue_invalid(),
            FieldIssueKind::Conflict => messages::catalog_issue_conflict(),
            FieldIssueKind::InsufficientCapacity => messages::catalog_issue_insufficient(),
            FieldIssueKind::ReferenceDifference => messages::catalog_issue_reference(),
            FieldIssueKind::Unverifiable => messages::catalog_issue_unverifiable(),
        };
        messages::catalog_field_issue(self.field.label_message(), reason)
    }
}
pub(crate) fn add_issue(issues: &mut Vec<FieldIssue>, field: CatalogField, kind: FieldIssueKind) {
    let issue = FieldIssue { field, kind };
    if !issues.contains(&issue) && issues.len() < MAX_PROJECTED_FIELD_ISSUES {
        issues.push(issue);
    }
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct CatalogModel {
    pub id: String,
    /// Present for documentation-backed membership; absent in legacy/live catalogs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership_origin: Option<EvidenceOrigin>,
    pub label: String,
    pub context: Option<u64>,
    pub output: Option<u64>,
    pub effort: Option<CapabilityMetadata>,
    pub context_source: String,
    pub output_source: String,
    #[serde(default)]
    pub metadata: ModelMetadata,
    #[serde(default)]
    pub issues: Vec<FieldIssue>,
}
impl CatalogModel {
    pub fn has_issue(&self, field: CatalogField) -> bool {
        self.issues.iter().any(|issue| issue.field == field)
    }
}

#[cfg(test)]
mod localization_tests {
    use super::*;
    use clew::i18n::LocaleSnapshot;

    #[test]
    fn field_issue_uses_semantic_fields_and_localized_reason() {
        let issue = FieldIssue {
            field: CatalogField::Context,
            kind: FieldIssueKind::Conflict,
        };
        for (language, field, reason) in [
            ("en", "Context limit", "Conflicting"),
            ("zh-Hans", "上下文上限", "字段值冲突"),
            ("zh-Hant", "上下文上限", "欄位值衝突"),
        ] {
            let text = LocaleSnapshot::new(language)
                .unwrap()
                .format(&issue.summary_message());
            assert!(text.contains(field) && text.contains(reason), "{text}");
        }
    }

    #[test]
    fn legacy_evidence_preserves_raw_provenance_without_guessing_its_language() {
        let evidence: Evidence = serde_json::from_value(serde_json::json!({
            "state":"Supported", "source":"目录/原始字段"
        }))
        .unwrap();
        assert!(evidence.origin.is_none());
        for language in ["en", "zh-Hans", "zh-Hant"] {
            assert_eq!(
                LocaleSnapshot::new(language)
                    .unwrap()
                    .text(&evidence.source_message()),
                "目录/原始字段"
            );
        }
    }

    #[test]
    fn structured_evidence_roundtrips_and_localizes_without_rewriting_provenance() {
        let evidence = Evidence::new(Support::Supported, "目录/input_modalities").with_origin(
            EvidenceOrigin::Catalog {
                path: "/input_modalities".to_owned(),
                valid: true,
            },
        );
        let json = serde_json::to_value(&evidence).unwrap();
        assert_eq!(json["source"], "目录/input_modalities");
        let restored: Evidence = serde_json::from_value(json).unwrap();
        let en = LocaleSnapshot::new("en")
            .unwrap()
            .text(&restored.source_message());
        let zh = LocaleSnapshot::new("zh-Hant")
            .unwrap()
            .text(&restored.source_message());
        assert_eq!(en, "Current endpoint catalog /input_modalities");
        assert_eq!(zh, "目前端點目錄/input_modalities");
        assert_eq!(restored.source, evidence.source);
    }
}
