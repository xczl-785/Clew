# agent-runtime

## Quick Read

- **id**: `agent-runtime`
- **name**: Agent 确定性运行时
- **summary**: 驱动 Model—Tool 循环，组装并约束每个 Step 的供应商无关上下文，并维护生命周期、因果关系、终止预算和可审计 Trace。
- **scope**: 包含单个 Session 内的串行 Turn/Step 执行、稳定 Agent instructions、当前 History 投影与 ToolSpec 的请求组装、规范字节容量准入、工具调用批次、模型/工具预算及可选模型请求期限；不包含自动摘要生成、真正的并发执行、取消或 Subagent。
- **entry_points**:
  - `Agent::run_turn`
  - `Model::sample`
  - `Agent::trace_records`
- **shared_with**:
  - `bounded-repository-access`
  - `durable-thread-recovery`
  - `cli-views`
- **check_on_change**:
  - Call 必须先于工具执行，Output 必须配回原 Call。
  - 工具失败仍可继续，History/Model/预算失败必须明确结束 Turn。
  - 生命周期 ID 表达归属，EventSequence 表达顺序。
- **last_verified**: 2026-09-04

## Capability Summary

Agent 是循环和终止条件的唯一控制主体，Model 只返回最终文本或有序工具意图批次。
Agent 分配内部 CallId，History 校验 Call/Output 因果，工具不接触身份生成。
每个 Turn 使用显式模型请求预算和工具调用预算；TraceRecord 独立记录生命周期归属和事件顺序。
`tests/support/` 中的确定性 Model 替身为这些行为提供离线验证基线；它不属于产品库 API 或 CLI Provider。
可选 ModelRequestTiming 为真实 Provider 请求增加等待观察阈值和总期限，不把等待时间误称为 Provider 活性证明。
Model 失败只把稳定大类和可选低基数原因码带入 Trace，原始诊断仍留在错误边界内。
Agent 在每个 Step 将稳定 instructions、当前 History 投影和 ToolSpec 组装为 ModelRequest；instructions 不进入 History。完整请求超过显式规范字节上限时，在 Model 调用前以稳定失败结束 Turn。
配置持久 Thread store 后，Agent 按副作用边界先追加领域事实，再请求 Model、执行工具或向调用者确认成功。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `Agent::run_turn` | 接收一个自然语言问题 | `src/agent/mod.rs` — `Agent::run_turn` | 创建 Turn 并串行驱动多个 Step |
| `Model::sample` | 每个允许的模型请求 | `src/model/mod.rs` — `Model::sample` | 产品实现为 DeepSeek adapter；确定性替身仅在 `tests/support/` |
| `Agent::trace_records` | 测试或 Interface 获取当前 Turn 执行记录 | `src/agent/mod.rs` — `Agent::trace_records` | Trace 不回流给 Model |
| `Agent::with_thread_store` | 新 Session 绑定已有或新建的持久 Thread | `src/agent/mod.rs` — `Agent::with_thread_store` | 注入重建 History，并校验 Thread 与 Repository Binding |

## Current Rules

### AR-001: Agent owns the loop

Agent 决定何时请求 Model、记录 Call、执行工具、记录 Output，以及继续、完成或失败 Turn；Model 和 History 不反向控制生命周期。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`
- test: `tests/m1_2_tool_loop.rs` — `agent_records_call_before_output_and_samples_again`

### AR-002: Call/Output causality is enforced

Agent 在执行工具前生成并记录内部 CallId；History 拒绝重复 Call、未知 Output 和重复 Output。ProviderCallId 只保存供应商关联，不替代内部身份。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`; `src/history/mod.rs` — `InMemoryHistory::append_call_batch`, `InMemoryHistory::append_output`
- test: `tests/m1_2_tool_loop.rs` — `repeated_provider_call_id_does_not_reuse_the_agent_owned_call_id`

### AR-003: Tool failure is recoverable

工具失败形成 FunctionCallOutput 并进入下一次模型请求，不直接产生 TurnFailed；History 拒绝、Model 失败和预算耗尽属于 Turn 失败。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`
- tests: `tests/m1_2_tool_loop.rs` — `recoverable_tool_failure_is_recorded_and_shown_to_the_model`; `tests/m1_1_minimal_loop.rs` — `agent_classifies_model_failure_and_preserves_diagnostics`

### AR-004: Every Turn has a model request budget

每个 Agent 必须获得正数 `max_model_requests_per_turn`；达到上限后，在下一次 Model 请求前失败，不伪造回答，也不撤销此前真实 Call/Output。

**Evidence**:
- implementation: `src/agent/mod.rs` — `AgentLimits`, `Agent::run_turn`
- test: `tests/model_request_budget.rs` — `exceeding_the_budget_fails_before_another_model_request`

### AR-005: Trace order and lifecycle scope are separate

ThreadId/SessionId 由创建或恢复生命周期的上层提供；Agent 生成 TurnId、StepId、CallId 和 EventSequence。生命周期 ID 只表达归属，Session 内递增的 EventSequence 表达执行顺序。

**Evidence**:
- implementation: `src/agent/mod.rs` — `SessionIdentity`, `TraceRecord`, `Agent::run_turn`
- test: `tests/lifecycle_trace.rs` — `trace_records_keep_session_order_while_turn_and_step_ids_follow_their_scopes`

### AR-006: Model waiting and request deadline have different meanings

达到等待阈值只记录 `ModelWaitThresholdReached`；模型仍可继续运行。达到总期限才产生 `DeadlineExceeded` 并失败 Turn。未配置 timing 的确定性模型保持无墙钟期限。

**Evidence**:
- implementation: `src/agent/mod.rs` — `ModelRequestTiming`, `sample_model`
- tests: `tests/model_request_timing.rs` — 全部命名测试

### AR-007: Core Trace records transitions, not activity volume

核心 Trace 为生命周期和控制面状态转换各记录一次事件，不记录 token、SSE chunk、文件行或逐扫描项。Model 失败可附带供应商无关的低基数原因码，但不复制原始诊断或 Provider 正文。

**Evidence**:
- implementation: `src/agent/mod.rs` — `TraceEvent`, `TraceRecord`; `src/model/mod.rs` — `ModelErrorReason`
- tests: `tests/m1_1_minimal_loop.rs` — `agent_classifies_model_failure_and_preserves_diagnostics`

### AR-008: A model tool response remains one ordered history batch

Agent 为批次中每个调用分配内部 CallId，再由 History 原子记录整个 FunctionCallBatch；只有写入成功后才按 Provider 顺序执行。普通工具失败形成 Output，但不取消同批后续调用；下一次模型请求等待整个批次处理完成。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`; `src/history/mod.rs` — `FunctionCallBatch`, `InMemoryHistory::append_call_batch`
- tests: `tests/multiple_tool_calls.rs` — `records_one_model_batch_then_executes_every_call_serially_in_model_order`, `a_recoverable_failure_does_not_cancel_later_calls_in_the_batch`

### AR-009: Tool fan-out and concurrency are explicit limits

Agent 在批次准入前检查 `max_tool_calls_per_turn`，超限批次零执行。`max_parallel_tool_calls` 当前必须为 1，并通过调度分组壳表达未来并发边界；大于 1 会在配置创建时被拒绝。

**Evidence**:
- implementation: `src/agent/mod.rs` — `AgentLimits`, `Agent::run_turn`
- tests: `tests/multiple_tool_calls.rs` — `rejects_an_entire_batch_before_execution_when_the_turn_tool_budget_is_exceeded`, `validates_tool_and_parallel_limits_explicitly`

### AR-010: Model context is assembled separately from History

Agent 在每个 Step 提供同一份代码理解 instructions，并与当时的 History 投影和 ToolSpec 共同组成 ModelRequest。History 不保存 system instructions；显式 checkpoint 摘要作为非对话型替代上下文进入投影，而不是伪装成用户或助手消息。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`, `CODE_UNDERSTANDING_INSTRUCTIONS`
- contract: `src/model/mod.rs` — `ModelRequest`
- test: `tests/model_tool_specs.rs` — `agent_supplies_the_same_instructions_and_tool_view_to_each_model_step`

### AR-011: Context capacity fails before Model sampling

`AgentLimits` 必须提供正数 `max_model_request_bytes`。Agent 对完整供应商无关 ModelRequest 的规范 JSON UTF-8 字节数执行准入；超限记录 `ContextLimitReached` 并持久化 `TurnFailed(context_limit)`，不产生 `ModelRequested`，也不调用 Model。该数值是确定性工程门槛，不是 Provider token 估算。

**Evidence**:
- implementation: `src/model/mod.rs` — `ModelRequest::encoded_size_bytes`; `src/agent/mod.rs` — `Agent::run_turn`
- test: `tests/m3_3_context_compaction.rs` — `oversized_request_fails_before_model_sampling_and_persists_a_terminal`

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| Model 契约 | 成功、工具意图和失败仍映射为既定 Turn 结果 | `tests/m1_1_minimal_loop.rs`, `tests/m1_2_tool_loop.rs` — 全部命名测试 |
| ModelRequest 上下文 | instructions 在每个 Step 保持稳定且与 History、ToolSpec 分离 | `tests/model_tool_specs.rs` — `agent_supplies_the_same_instructions_and_tool_view_to_each_model_step`; `src/model/deepseek.rs` — `maps_history_provider_call_ids_and_tool_specs_without_internal_call_ids` |
| 上下文容量 | 完整请求在 Model 前计量，超限值、终态和 Trace 保持稳定 | `tests/m3_3_context_compaction.rs` — `oversized_request_fails_before_model_sampling_and_persists_a_terminal` |
| History | Call/Output 顺序、唯一性和失败关闭行为不变 | `src/history/mod.rs` — `InMemoryHistory` 及其单元测试; `src/agent/mod.rs` — `history_rejection_fails_closed_before_the_tool_runs` |
| 工具批次 | 批次原子记录、串行顺序、失败继续和总预算准入 | `tests/multiple_tool_calls.rs` — 全部命名测试 |
| 终止 | 最后一次允许请求可完成；下一请求被拒绝 | `tests/model_request_budget.rs` — 全部命名测试 |
| 生命周期 Trace | 连续 Turn 的计数重置范围和事件序号保持正确 | `tests/lifecycle_trace.rs` — 全部命名测试 |
| Model 失败观测 | 安全原因码可见，原始诊断不进入 Trace | `tests/m1_1_minimal_loop.rs` — `agent_classifies_model_failure_and_preserves_diagnostics`; `src/main.rs` — `trace_exposes_a_safe_model_reason_without_the_raw_diagnostic` |
| 真实仓库闭环 | 搜索、读取、回答仍由同一 Agent 循环驱动 | `tests/m1_3_real_repository.rs` — `r1_searches_then_reads_real_fixture_evidence_before_answering` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| Repository Binding 只读边界 | Agent 只能通过 ToolExecutor 使用已经绑定的仓库能力 | yes，`bounded-repository-access` |
| 用户/操作者视图隔离 | Agent 只提供结果与 TraceRecord，不负责混合渲染 | yes，`cli-views` |
| 持久事实提交顺序 | Agent 决定事实何时先行写入，store 负责耐久追加与恢复投影 | yes，`durable-thread-recovery` |

## Uncertainties

- CLI 使用的每 Turn 工具调用上限 16 尚未经过代表性仓库负载校准。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| CLI composition root | 组装 Model、ToolRegistry、预算和 SessionIdentity | `src/main.rs` — `run`, `CliArguments::parse` |
| 集成测试 | 验证正常、失败、预算和生命周期路径 | `tests/m1_1_minimal_loop.rs`, `tests/m1_2_tool_loop.rs`, `tests/model_request_budget.rs`, `tests/lifecycle_trace.rs` |
| M3.3 walkthrough | 展示容量失败 Trace 与 checkpoint 后的实际 ModelRequest History | `examples/m3_3_context_compaction_walkthrough.rs` |

## Archive Pointer

- 当前阶段、参数校准和后续能力触发条件见 `docs/STATUS.md`。
