use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    content: String,
    is_error: bool,
}

impl ToolResult {
    pub fn success(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
        }
    }

    pub fn failure(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
        }
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    pub fn is_error(&self) -> bool {
        self.is_error
    }
}

pub trait ToolExecutor {
    fn execute(&mut self, tool_name: &str, arguments: &str) -> ToolResult;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInvocation {
    tool_name: String,
    arguments: String,
}

impl ToolInvocation {
    pub fn tool_name(&self) -> &str {
        &self.tool_name
    }

    pub fn arguments(&self) -> &str {
        &self.arguments
    }
}

pub struct ScriptedTool {
    results: VecDeque<ToolResult>,
    received_invocations: Vec<ToolInvocation>,
}

impl ScriptedTool {
    pub fn respond_with(result: ToolResult) -> Self {
        Self {
            results: [result].into(),
            received_invocations: Vec::new(),
        }
    }

    pub fn received_invocations(&self) -> &[ToolInvocation] {
        &self.received_invocations
    }
}

impl ToolExecutor for ScriptedTool {
    fn execute(&mut self, tool_name: &str, arguments: &str) -> ToolResult {
        self.received_invocations.push(ToolInvocation {
            tool_name: tool_name.to_owned(),
            arguments: arguments.to_owned(),
        });

        self.results
            .pop_front()
            .unwrap_or_else(|| ToolResult::failure("scripted tool has no result remaining"))
    }
}

pub struct NoTools;

impl ToolExecutor for NoTools {
    fn execute(&mut self, tool_name: &str, _arguments: &str) -> ToolResult {
        ToolResult::failure(format!("tool is not available: {tool_name}"))
    }
}
