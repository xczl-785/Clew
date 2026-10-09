# deepseek-provider

本文保存退役前的专项适配记录，仅供历史追溯。2026-10-08模型管理重整时移除旧DeepSeek包装和CLI。2026-10-09用户澄清：SDK专项与自定义需要共存；专项以新接入类型承载，旧入口不恢复。当前规则与诊断能力归[model-services](../capabilities/model-services.md)。下文入口和证据描述原实现，不是当前操作指南。

## Quick Read

- **id**: `deepseek-provider`
- **name**: DeepSeek 模型适配
- **summary**: 保留DeepSeek公开兼容适配入口；应用启动、命名profile及通用协议路径由model-services拥有，原wrapper通过genai规范化结果。
- **scope**: 包含 DeepSeek 认证入口、流式聚合、多工具批次协议映射、传输超时及临时故障分类；adapter 自身不执行重试，也不包含 thinking 状态续接、真正的并行执行或实时心跳展示。
- **entry_points**:
  - `DeepSeekModel::new`
  - `DeepSeekModel::sample`
  - `codebase-agent ask|trace --provider deepseek`
- **shared_with**:
  - `agent-runtime`
  - `cli-views`
- **check_on_change**:
  - `DP-001`、`DP-005`：History、CallId 或 system instructions 映射变化。
  - `DP-002`：流式聚合、工具批次或协议错误分类变化。
  - `DP-003`：传输超时、临时故障分类或 Harness 请求期限变化。
  - `DP-004`：凭据或 thinking 配置变化。
- **last_verified**: 2026-09-24

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `DeepSeekModel::new` | composition root 选择 DeepSeek | `src/model/deepseek.rs` | 配置模型名及连接/读取空闲超时 |
| `ModelCompactor::new(DeepSeekModel::new(...))` | composition root 配置真实摘要压缩 | `src/main.rs`, `src/compaction.rs` | 使用独立客户端、当前上下文和无工具压缩请求 |
| `DeepSeekModel::sample` | Agent 发起一个 ModelRequest | `src/model/deepseek.rs` | 使用流式 API，返回聚合结果 |
| `deepseek_token_calibration` | 校准 adapter 估算与 Provider usage | `examples/deepseek_token_calibration.rs` | 真实调用；只输出计数和误差，不输出凭据 |
| `deepseek_compaction_quality` | 评价真实摘要保真 | `examples/deepseek_compaction_quality.rs` | 仅使用虚构任务数据和稳定事实标记 |
| `--provider deepseek` | 用户显式选择内置DeepSeek | `src/main.rs` — `resolve_model_selection` | 应用使用ConfiguredModel，选择与配置规则见model-services |

## Current Rules

### DP-001: Provider history preserves provider identity only

FunctionCall 使用已经保存的 ProviderCallId 重建助手工具调用，FunctionCallOutput 使用相同 ProviderCallId 回传；Agent 内部 CallId 不发送给 Provider。

**Evidence**:
- implementation: `src/model/deepseek.rs` — `to_genai_request`
- test: `src/model/deepseek.rs` — `maps_history_provider_call_ids_and_tool_specs_without_internal_call_ids`

### DP-002: Streaming is normalized at the Model boundary

流式响应形成最终文本或一个非空有序工具调用批次。批次整体完成身份和参数解析后才交给 Agent；同批重复 ProviderCallId、畸形参数、空身份、空结果和缺失终止事件返回 `InvalidResponse`，并分别附带不含响应正文的稳定原因码；第三方流解析失败统一为 `ProviderResponseParse`。

**Evidence**:
- implementation: `src/model/deepseek.rs` — `ProviderTurn`, `map_provider_turn`
- tests: `src/model/deepseek.rs` — `maps_final_text_or_one_provider_tool_call`, `maps_multiple_tool_calls_and_rejects_duplicate_ids_or_malformed_arguments`

### DP-003: Transport timeout and Harness deadline remain separate

DeepSeek adapter 配置连接和逐次读取空闲超时；Agent 另行执行整个模型请求期限。底层 keepalive 可以刷新读取计时，但当前不会成为上层 TraceEvent。

adapter 将 HTTP 429 分类为速率限制，将 HTTP 5xx 和明确的请求传输／流式传输错误标记为临时故障；认证、4xx 请求拒绝、响应解析和协议错误不标记为可重试。是否重试、次数、退避和跨尝试总期限由 Agent 决定；adapter 不自行重发。

**Evidence**:
- implementation: `src/model/deepseek.rs` — `DeepSeekModel::new`, `map_genai_error`; `src/agent/mod.rs` — `ModelRequestTiming`, `sample_model`
- tests: `tests/model_request_timing.rs` — 全部命名测试；`src/model/deepseek.rs` — `classifies_provider_status_without_exposing_it_as_a_normal_response`

### DP-004: Credentials and thinking are bounded explicitly

真实入口要求非空 `DEEPSEEK_API_KEY`，可从被忽略的 `.env.local` 加载；应用不保存或输出 key。首版请求显式发送 `thinking.type=disabled`。

**Evidence**:
- implementation: `src/main.rs` — `load_local_environment`, `run`; `src/model/deepseek.rs` — `to_genai_request`
- configuration boundary: `.gitignore` — 本地环境文件忽略规则

### DP-005: Agent instructions use the Provider system channel

DeepSeek adapter 将供应商无关的 `ModelRequest.instructions` 映射为 `ChatRequest.system`；用户、助手工具调用和工具结果仍只来自 History。

**Evidence**:
- implementation: `src/model/deepseek.rs` — `to_genai_request`
- test: `src/model/deepseek.rs` — `maps_history_provider_call_ids_and_tool_specs_without_internal_call_ids`

## Impact Surface

| Change area | Recheck |
| --- | --- |
| History 与 Provider 身份映射 | `DP-001` |
| 流式聚合、工具协议和错误分类 | `DP-002` |
| 传输超时与 Harness 期限 | `DP-003`; [`agent-runtime`](../capabilities/agent-runtime.md): `AR-006` |
| 凭据与 thinking | `DP-004` |
| System instructions | `DP-005` |
| CLI 内容隔离 | [`cli-views`](../capabilities/cli-views.md): `CV-001`, `CV-002`, `CV-005` |

## Shared Rules Dependency

| Shared boundary | Canonical rules |
| --- | --- |
| Model 请求总期限与上下文组装 | [`agent-runtime`](../capabilities/agent-runtime.md): `AR-006`, `AR-010` |
| 用户/操作者视图隔离 | [`cli-views`](../capabilities/cli-views.md): `CV-001`, `CV-002`, `CV-005` |

## Uncertainties

- 真实延迟分布尚未形成代表性样本，当前连接超时、读取空闲超时、等待阈值和 Harness 总期限均为明确但待校准的初值。
- 当前 adapter 估算经三个真实样本确认是保守近似而非精确 tokenizer；在无法证明本地 tokenizer 与当前服务端模型及 chat template 同构前，不把它接入生产路径。Provider 返回的 usage 是 hybrid 计量的权威锚点。详见 [2026-09-21 校准快照](../archive/2026-09-21-context-calibration.md)。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| CLI composition root | 选择 DeepSeek、配置期限、真实模型压缩和仓库工具 | `src/main.rs` |
| Agent runtime | 通过通用 Model trait 采样，不依赖 genai 类型 | `src/agent/mod.rs` |
