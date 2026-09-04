# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前教学、设计与实现工作的唯一过程状态入口 |
| State | `m4-ready-for-scenario-selection` |
| Truth sources | 协作闭环来自 `WORKFLOW.md`；稳定行为来自 `BEHAVIOR_CONTRACT.md`；模块责任来自 `ARCHITECTURE.md`；里程碑目标与顺序来自 `PRACTICE_PLAN.md` |
| Downstream target | 在真实仓库上验证最小 Harness 的迁移性、回答质量和具体瓶颈 |
| Current exit condition | 固定首个熟悉小型业务仓库、问题、预期证据、Trace 观察点与失败判据 |
| Post-exit disposition | 按小型业务仓库、大型 C++/混合仓库、Codex workspace 顺序执行压力测试 |

## Phase

`design / M4 real-repository validation`

M1-M3 主线已完成并经学习者走查接受。过去的实现、验收和设计取舍见只用于追溯的 [M1-M3 Recap](M1-M3_RECAP.md)；当前已实现能力及验证入口见 [Capability Index](capabilities/README.md)。

M4 是真实仓库压力测试，不是在没有证据时扩展产品形态。C++ C2 的一次真实 Trace 曾使用 6 个 Step、13 个工具调用，已经暴露上下文增长与工具预算压力，但单个样本不足以决定默认值或新适配器。

## Current action

当前唯一推荐动作是：

> 为 M4.1 选择一个熟悉的小型业务仓库，并在运行前固定一个具体代码理解问题、预期证据、Trace 观察点和失败判据。

按 [WORKFLOW.md](WORKFLOW.md) 先把该切片分类为控制面、机械实现或混合切片；M4 的仓库、问题、已知事实和失败判据需要学习者确认。Git、CodeGraph 或 LSP 适配器只有在基础工具被 Trace 和回答质量证明为具体瓶颈后才进入实现。

## Current gate

| 决定或交付物 | 状态 | 阻塞范围 | 解除条件 |
| --- | --- | --- | --- |
| M4.1 熟悉的小型业务仓库 | `design` | M4.2 | 固定仓库、问题、预期证据、Trace 观察点和失败判据 |

`blocked` 表示当前切片存在明确前置条件；`deferred` 表示触发条件尚未发生，后续 Agent 不得提前展开。

## Deferred decisions

这些问题仍可能影响后续工作，但当前没有足够证据或前置条件：

| 问题 | 当前方向 | 进入条件 |
| --- | --- | --- |
| 同一进程连续输入多个问题 | 当前 CLI 以单次问题或跨进程 `--resume` 为入口；领域语义不封死同一 Session 的多 Turn | M4 走查证明现有入口无法完成所需的连续交互或观察 |
| OpenAI API 接入 | DeepSeek 仍是首个真实 Provider；不把 ChatGPT/Codex 登录当作 API 凭据 | 具备独立 OpenAI API key 与计费，并出现验证第二 Provider 的明确学习目标 |
| 外部 TraceSink、OpenTelemetry 和投递失败策略 | 保留内存 TraceRecord 为 Harness 事实，不预设外部投递抽象 | 出现第二个真实 Trace 消费者，或 M4 证明当前观测入口不足 |
| Provider 实时活性与恢复策略 | 继续依赖底层 read timeout、Harness 总期限和等待观察事件；不把阈值事件解释为 Provider 失活 | M4 出现可复现的活性诊断缺口，或主动开启取消/重试专题 |
| 工具调用总预算初值 | CLI 的 16 仍是验证值，不是稳定产品默认值 | 收集一批真实 Provider 样本；最迟在 M4 大仓库验证时复核 |
| 工具并行执行 | 当前只接受 `max_parallel_tool_calls = 1` | Future study 5 被学习者主动开启，并先固定取消传播、并发安全、提交顺序和竞态测试 |

本文件只保存仍会影响下一动作的过程事实。决定被接受后写回对应稳定文档；结束态过程材料迁入明确的 traceback-only recap，不在这里累积聊天式历史。
