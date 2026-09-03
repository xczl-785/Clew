# cli-views

## Quick Read

- **id**: `cli-views`
- **name**: 用户与操作者 CLI 视图
- **summary**: 通过 `ask` 和 `trace` 分别展示最终回答与结构化执行过程，避免内容相互泄露。
- **scope**: 包含当前非交互 CLI 的两种输出及显式 Scripted/DeepSeek Provider 选择；不包含 TUI、Server 或持久化运行查询。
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

CLI 作为 composition root 组装当前确定性 Agent 场景。
`ask` 面向使用者，只呈现最终回答或稳定错误。
`trace` 面向操作者，只呈现 TraceRecord JSONL 和结束状态。
两个命令消费相同领域结果，但 M1 中分别重新运行确定性场景。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `ask` | 用户需要代码问题的最终答案 | `src/main.rs:62` | 成功时只写回答正文 |
| `trace` | 操作者需要执行事件和结束状态 | `src/main.rs:67` | 每个 TraceRecord 输出一行 JSON |
| `trace_json` | 将领域 TraceRecord 投影为 CLI JSON | `src/main.rs:91` | 不改变事件语义 |

## Current Rules

### CV-001: User output excludes observability data

`ask` 只输出最终回答或面向用户的稳定错误，不混入 TraceEvent、工具正文或底层模型诊断。

**Evidence**: `src/main.rs:62`, `tests/cli_views.rs:21`

### CV-002: Operator output excludes conversation content

`trace` 输出结构化事件和结束状态，但不回显用户问题、工具正文、最终回答或底层模型诊断。

**Evidence**: `src/main.rs:67`, `tests/cli_views.rs:29`

### CV-003: Lifecycle fields survive projection

JSONL 记录携带 EventSequence、ThreadId、SessionId、TurnId 和可选 StepId；Turn 级事件的 StepId 为 null。

**Evidence**: `src/main.rs:141`, `tests/cli_views.rs:43`

### CV-004: CLI keeps deterministic and real-provider paths explicit

未指定 Provider 时，CLI 保留固定 R1 ScriptedModel 场景；显式使用 `--provider deepseek` 时才读取 DeepSeek 凭据并进入真实网络模型。两条路径共用同一个 Agent 和工具实现。

**Evidence**: `src/main.rs`, `tests/cli_views.rs`

### CV-005: Operator errors expose safe reasons only

`trace` 的 `model_failed` 事件始终包含稳定错误大类；Model 能安全细分时再附加低基数 `reason`。该字段不包含用户问题、工具正文、原始 Provider 响应或诊断字符串；没有可靠原因时省略，而不是输出猜测。

**Evidence**: `src/main.rs` 单元测试, `tests/m1_1_minimal_loop.rs`

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| 参数解析 | 命令、仓库根和问题仍映射到唯一 Agent 运行 | `src/main.rs:24` |
| 用户视图 | 回答与稳定错误中没有观测内容 | `tests/cli_views.rs:21` |
| 操作者视图 | JSONL 可解析且没有对话/工具正文泄露 | `tests/cli_views.rs:29` |
| Model 失败原因 | 安全原因码可见且原始诊断不可见 | `src/main.rs` 单元测试 |
| 生命周期字段 | JSON 字段与 TraceRecord 作用域一致 | `tests/cli_views.rs:43` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| TraceRecord 语义 | Interface 只投影 Agent 已产生的记录，不重新生成生命周期事实 | yes，`agent-runtime` |

## Uncertainties

- 等待阈值目前只在 Turn 结束后的 `trace` 结果中可见，不是实时进度 UI。
- M3 持久化之前，`ask` 和 `trace` 不能查看同一次历史运行。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| 本地学习者 | 运行固定问题并分别观察答案和 Trace | `README.md` 的“当前可运行的 M1 场景” |
| CLI 集成测试 | 验证输出互斥和 JSON 生命周期字段 | `tests/cli_views.rs` |

## Archive Pointer

- CLI 当前阶段与下一步只见 `docs/STATUS.md`。
