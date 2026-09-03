# deepseek-provider

## Quick Read

- **id**: `deepseek-provider`
- **name**: DeepSeek 模型适配
- **summary**: 通过 `genai` 把通用 instructions、History 与 ToolSpec 映射到 DeepSeek，并将流式结果规范化为 ModelResponse 或稳定 ModelError。
- **scope**: 包含 DeepSeek 认证入口、流式聚合、多工具批次协议映射和传输超时；不包含自动重试、thinking 状态续接、真正的并行执行或实时心跳展示。
- **entry_points**:
  - `DeepSeekModel::new`
  - `DeepSeekModel::sample`
  - `codebase-agent ask|trace --provider deepseek`
- **shared_with**:
  - `agent-runtime`
  - `cli-views`
- **check_on_change**:
  - 内部 CallId 不得作为 Provider 身份发出。
  - thinking 保持显式关闭；工具批次必须完整保序，身份无歧义且参数为合法 JSON。
  - 凭据不得写入、回显或进入 Trace。
- **last_verified**: 2026-09-03

## Capability Summary

DeepSeekModel 是通用 Model trait 的真实网络实现，`genai` 只负责 Provider 协议和 HTTP。
适配器将 ModelRequest.instructions 映射为独立 system prompt，不把它伪装成对话 History。
适配器重建 Provider 可见 History，并使用既有 ProviderCallId 配对工具结果。
流式内容在 Model 边界聚合为最终文本或保持 Provider 顺序的工具意图批次；协议异常成为稳定错误。
Agent 仍然拥有工具循环、History 写入和总请求期限。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `DeepSeekModel::new` | composition root 选择 DeepSeek | `src/model/deepseek.rs` | 配置模型名及连接/读取空闲超时 |
| `DeepSeekModel::sample` | Agent 发起一个 ModelRequest | `src/model/deepseek.rs` | 使用流式 API，返回聚合结果 |
| `--provider deepseek` | 用户显式选择真实 Provider | `src/main.rs` | 从环境或 `.env.local` 读取 key |

## Current Rules

### DP-001: Provider history preserves provider identity only

FunctionCall 使用已经保存的 ProviderCallId 重建助手工具调用，FunctionCallOutput 使用相同 ProviderCallId 回传；Agent 内部 CallId 不发送给 Provider。

**Evidence**: `src/model/deepseek.rs`, `model::deepseek::tests::maps_history_provider_call_ids_and_tool_specs_without_internal_call_ids`

### DP-002: Streaming is normalized at the Model boundary

流式响应形成最终文本或一个非空有序工具调用批次。批次整体完成身份和参数解析后才交给 Agent；同批重复 ProviderCallId、畸形参数、空身份、空结果和缺失终止事件返回 `InvalidResponse`，并分别附带不含响应正文的稳定原因码；第三方流解析失败统一为 `ProviderResponseParse`。

**Evidence**: `src/model/deepseek.rs`, `model::deepseek::tests::maps_final_text_or_one_provider_tool_call`, `model::deepseek::tests::maps_multiple_tool_calls_and_rejects_duplicate_ids_or_malformed_arguments`

### DP-003: Transport timeout and Harness deadline remain separate

DeepSeek adapter 配置连接和逐次读取空闲超时；Agent 另行执行整个模型请求期限。底层 keepalive 可以刷新读取计时，但当前不会成为上层 TraceEvent。

**Evidence**: `src/model/deepseek.rs`, `tests/model_request_timing.rs`

### DP-004: Credentials and thinking are bounded explicitly

真实入口要求非空 `DEEPSEEK_API_KEY`，可从被忽略的 `.env.local` 加载；应用不保存或输出 key。首版请求显式发送 `thinking.type=disabled`。

**Evidence**: `src/main.rs`, `src/model/deepseek.rs`, `.gitignore`

### DP-005: Agent instructions use the Provider system channel

DeepSeek adapter 将供应商无关的 `ModelRequest.instructions` 映射为 `ChatRequest.system`；用户、助手工具调用和工具结果仍只来自 History。

**Evidence**:
- implementation: `src/model/deepseek.rs` — `to_genai_request`
- test: `src/model/deepseek.rs` — `maps_history_provider_call_ids_and_tool_specs_without_internal_call_ids`

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| History 映射 | 一个 FunctionCallBatch 重建为一条含多个 ToolCall 的助手消息；Output 使用 ProviderCallId 且不泄露内部 CallId | `src/model/deepseek.rs` 单元测试 |
| 工具协议 | 三个 ToolSpec 在每个 Step 保持一致 | `tests/model_tool_specs.rs` |
| System instructions | 独立映射为 Provider system prompt，History 消息顺序保持不变 | `src/model/deepseek.rs` 单元测试 |
| 错误边界 | 认证、限流、请求拒绝、不可用、期限和协议错误保持可区分 | `src/model/deepseek.rs` 单元测试 |
| 协议错误观测 | 重复调用身份、畸形参数等安全原因码进入 Trace，原始诊断不进入 | `src/model/deepseek.rs`、`tests/m1_1_minimal_loop.rs`、`src/main.rs` 单元测试 |
| Harness 终止 | 等待阈值不终止，期限终止且保留 Trace | `tests/model_request_timing.rs` |
| CLI 隔离 | `ask` 与 `trace` 继续保持内容隔离 | `tests/cli_views.rs` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| Model 请求总期限 | DeepSeek adapter 返回的 Future 由 Agent 限定总等待时间 | yes，`agent-runtime` |
| 用户/操作者视图隔离 | Provider 原始诊断只进入 TurnError；Trace 只接收稳定大类和低基数安全原因码 | yes，`cli-views` |

## Uncertainties

- Rust 与 C++ fixture 均已完成真实 DeepSeek 闭环；较大仓库的兼容性和探索效率仍待 M4 验证。
- `genai` 不向上层暴露 SSE keepalive；实时活性事件、实时 Trace 投递、取消和自动重试属于已登记的后续升级项。
- 真实延迟分布尚未采集，当前 15/300/30/300 秒均为明确但待校准的初值。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| CLI composition root | 选择 DeepSeek、配置期限并绑定仓库工具 | `src/main.rs` |
| Agent runtime | 通过通用 Model trait 采样，不依赖 genai 类型 | `src/agent/mod.rs` |

## Archive Pointer

- 当前验证门禁与后续升级触发条件见 `docs/STATUS.md`。
