//! Shared protocol boundary. Adapters supply evidence from the selected route;
//! a protocol can veto unsupported wire roles, never grant missing evidence.
use super::ModelProtocol;

/// Wire representation, not a promise of selectable levels. The application
/// resolves actual levels, dialect, and overrides with the service/model facts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReasoningEncoding {
    #[default]
    Unspecified,
    ChatDialect,
    ResponsesEffort,
    GeminiThinking,
    AnthropicThinking,
}

impl ModelProtocol {
    pub fn reasoning_encoding(self) -> ReasoningEncoding {
        match self {
            Self::ChatCompletions => ReasoningEncoding::ChatDialect,
            Self::Responses => ReasoningEncoding::ResponsesEffort,
            Self::GeminiGenerateContent => ReasoningEncoding::GeminiThinking,
            Self::AnthropicMessages => ReasoningEncoding::AnthropicThinking,
        }
    }
}

/// Effective results for the selected model route. Missing route support or
/// model evidence is false; explicit image-role and Custom tool overrides
/// are resolved before assembly and cannot overrule a protocol boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub user_images: bool,
    pub tool_images: bool,
    pub incremental_tool_declarations: bool,
    pub mcp_tool_dispatch: bool,
    pub reasoning_encoding: ReasoningEncoding,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CapabilityEvidence {
    pub user_images: bool,
    pub tool_images: bool,
    pub incremental_tool_declarations: bool,
    pub mcp_tool_dispatch: bool,
}

impl ModelCapabilities {
    pub(super) fn resolve(protocol: ModelProtocol, route: CapabilityEvidence) -> Self {
        use ModelProtocol::*;
        Self {
            user_images: route.user_images,
            tool_images: matches!(
                protocol,
                Responses | GeminiGenerateContent | AnthropicMessages
            ) && route.tool_images,
            incremental_tool_declarations: protocol == Responses
                && route.incremental_tool_declarations,
            mcp_tool_dispatch: protocol == ChatCompletions && route.mcp_tool_dispatch,
            reasoning_encoding: protocol.reasoning_encoding(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_vetoes_unsupported_roles_and_does_not_grant_unknown_capability() {
        use ModelProtocol::*;
        let all = CapabilityEvidence {
            user_images: true,
            tool_images: true,
            incremental_tool_declarations: true,
            mcp_tool_dispatch: true,
        };
        for (protocol, roles, reasoning) in [
            (
                ChatCompletions,
                (true, false, false, true),
                ReasoningEncoding::ChatDialect,
            ),
            (
                Responses,
                (true, true, true, false),
                ReasoningEncoding::ResponsesEffort,
            ),
            (
                GeminiGenerateContent,
                (true, true, false, false),
                ReasoningEncoding::GeminiThinking,
            ),
            (
                AnthropicMessages,
                (true, true, false, false),
                ReasoningEncoding::AnthropicThinking,
            ),
        ] {
            let result = ModelCapabilities::resolve(protocol, all);
            assert_eq!(
                (
                    result.user_images,
                    result.tool_images,
                    result.incremental_tool_declarations,
                    result.mcp_tool_dispatch
                ),
                roles
            );
            assert_eq!(result.reasoning_encoding, reasoning);
            let unknown = ModelCapabilities::resolve(protocol, CapabilityEvidence::default());
            assert_eq!(
                unknown,
                ModelCapabilities {
                    reasoning_encoding: reasoning,
                    ..ModelCapabilities::default()
                }
            );
        }
    }
}
