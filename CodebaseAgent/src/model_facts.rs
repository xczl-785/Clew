//! Shared model evidence and catalog records; no discovery, reference or budget policy.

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
}
impl Evidence {
    pub fn new(state: Support, source: impl Into<String>) -> Self {
        Self {
            state,
            source: source.into(),
        }
    }
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct ModelMetadata {
    pub text_input: Evidence,
    pub text_output: Evidence,
    pub tools: Evidence,
    pub thinking: Evidence,
    pub chat: Evidence,
    pub responses: Evidence,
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
    pub fn label(self) -> &'static str {
        match self {
            Self::Context => "上下文上限",
            Self::Output => "输出上限",
            Self::InputModalities => "输入模态",
            Self::OutputModalities => "输出模态",
            Self::DisplayName => "显示名",
            Self::Name => "名称",
            Self::EffortLevels => "思考档位",
            Self::EffortDefault => "默认思考档",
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
    pub fn summary(self) -> String {
        let reason = match self.kind {
            FieldIssueKind::Invalid => "格式无效",
            FieldIssueKind::Conflict => "字段值冲突",
            FieldIssueKind::InsufficientCapacity => "容量不足以用于文本Agent",
            FieldIssueKind::ReferenceDifference => "与官网参考不同，采用目录",
            FieldIssueKind::Unverifiable => "缺少有效档位，默认档位未确认",
        };
        format!("{}：{reason}", self.field.label())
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
