# cli-views

## Quick Read

- **id**: `cli-views`
- **name**: 用户与操作者 CLI 视图
- **summary**: 通过 `ask` 和 `trace` 分别展示最终回答与结构化执行过程，避免内容相互泄露。
- **scope**: 包含当前非交互 CLI 的两种输出及 DeepSeek Provider 选择；不包含测试 Model、TUI、Server 或持久化运行查询。
- **entry_points**:
  - `codebase-agent ask`
  - `codebase-agent trace`
- **shared_with**:
  - `agent-runtime`
- **check_on_change**:
  - `ask` 不输出 Trace 或底层诊断。
  - `trace` 不回显问题、工具正文、最终回答或模型诊断。
  - 两种视图不复制 Agent 循环。
- **last_verified**: 2026-09-03

## Capability Summary

CLI 作为 composition root 组装当前 DeepSeek Agent 场景。
`ask` 面向使用者，只呈现最终回答或稳定错误。
`trace` 面向操作者，只呈现 TraceRecord JSONL 和结束状态。
两个命令消费相同领域结果，但每次命令执行都会启动一次独立 Agent 运行；当前没有持久化运行记录查询。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `ask` | 用户需要代码问题的最终答案 | `src/main.rs` — `run` 的 `ask` 分支 | 成功时只写回答正文 |
| `trace` | 操作者需要执行事件和结束状态 | `src/main.rs` — `run` 的 `trace` 分支 | 每个 TraceRecord 输出一行 JSON |
| `trace_json` | 将领域 TraceRecord 投影为 CLI JSON | `src/main.rs` — `trace_json` | 不改变事件语义 |

## Current Rules

### CV-001: User output excludes observability data

`ask` 只输出最终回答或面向用户的稳定错误，不混入 TraceEvent、工具正文或底层模型诊断。

**Evidence**:
- implementation: `src/main.rs` — `run` 的 `ask` 分支, `project_ask`, `user_error`
- test: `src/main.rs` — `ask_projection_contains_only_the_successful_answer`; `tests/cli_views.rs` — `ask_defaults_to_the_real_provider_and_reports_missing_credentials`

### CV-002: Operator output excludes conversation content

`trace` 输出结构化事件和结束状态，但不回显用户问题、工具正文、最终回答或底层模型诊断。

**Evidence**:
- implementation: `src/main.rs` — `run` 的 `trace` 分支, `project_trace`, `trace_json`
- test: `src/main.rs` — `trace_projection_keeps_success_events_and_scope_without_private_content`, `trace_exposes_a_safe_model_reason_without_the_raw_diagnostic`

### CV-003: Lifecycle fields survive projection

JSONL 记录携带 EventSequence、ThreadId、SessionId、TurnId 和可选 StepId；Turn 级事件的 StepId 为 null。

**Evidence**:
- implementation: `src/main.rs` — `trace_json`
- test: `src/main.rs` — `trace_projection_keeps_success_events_and_scope_without_private_content`

### CV-004: CLI exposes only the real provider

正常 `ask` 和 `trace` 只使用 DeepSeek；`--provider deepseek` 可显式声明，省略时也默认 DeepSeek。`scripted` 不是可选 Provider，确定性 Model 替身只存在于测试支持代码。

**Evidence**:
- implementation: `src/main.rs` — `CliArguments::parse`, `run`
- tests: `src/main.rs` — `defaults_to_deepseek_without_requiring_a_provider_flag`, `rejects_scripted_as_a_cli_provider`; `tests/cli_views.rs` — `ask_defaults_to_the_real_provider_and_reports_missing_credentials`, `scripted_is_not_an_available_cli_provider`

### CV-005: Operator errors expose safe reasons only

`trace` 的 `model_failed` 事件始终包含稳定错误大类；Model 能安全细分时再附加低基数 `reason`。该字段不包含用户问题、工具正文、原始 Provider 响应或诊断字符串；没有可靠原因时省略，而不是输出猜测。

**Evidence**:
- implementation: `src/main.rs` — `trace_json`
- tests: `src/main.rs` — `trace_exposes_a_safe_model_reason_without_the_raw_diagnostic`; `tests/m1_1_minimal_loop.rs` — `agent_classifies_model_failure_and_preserves_diagnostics`

### CV-006: Trace is a completed-run projection, not live delivery

当前 CLI 在 `Agent::run_turn` 返回后读取内存 TraceRecord 并输出 JSONL；等待阈值事件可供事后检查，但不能在同一次运行尚未返回时充当实时进度通知。

**Evidence**:
- implementation: `src/main.rs` — `run` 的 `trace` 分支, `project_trace`; `src/agent/mod.rs` — `Agent::trace_records`
- test: `src/main.rs` — `trace_projection_keeps_success_events_and_scope_without_private_content`

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| 参数解析 | 命令、仓库根和问题仍映射到唯一 Agent 运行 | `src/main.rs` — `CliArguments::parse`, `run` |
| 用户视图 | 回答与稳定错误中没有观测内容 | `src/main.rs` — `project_ask`, `ask_projection_contains_only_the_successful_answer` |
| 操作者视图 | JSONL 投影不包含对话/工具正文 | `src/main.rs` — `project_trace`, `trace_projection_keeps_success_events_and_scope_without_private_content` |
| Model 失败原因 | 安全原因码可见且原始诊断不可见 | `src/main.rs` — `trace_exposes_a_safe_model_reason_without_the_raw_diagnostic` |
| 生命周期字段 | JSON 字段与 TraceRecord 作用域一致 | `src/main.rs` — `trace_json`, `trace_projection_keeps_success_events_and_scope_without_private_content` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| TraceRecord 语义 | Interface 只投影 Agent 已产生的记录，不重新生成生命周期事实 | yes，`agent-runtime` |

## Uncertainties

- 无。Trace 的非实时边界已由 CV-006 明确记录。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| 命令行使用者与操作者 | 分别通过 `ask` 获取回答、通过 `trace` 检查控制面事件 | `README.md` — `当前可验证的 DeepSeek 场景` |
| CLI 集成测试 | 验证默认真实 Provider、缺少凭据失败和 scripted Provider 拒绝 | `tests/cli_views.rs` |

## Archive Pointer

- CLI 当前阶段与下一步只见 `docs/STATUS.md`。
