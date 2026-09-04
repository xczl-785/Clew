# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前教学、设计与实现工作的唯一过程状态入口 |
| State | `m4.0-walkthrough-ready` |
| Truth sources | 协作闭环来自 `WORKFLOW.md`；稳定行为来自 `BEHAVIOR_CONTRACT.md`；模块责任来自 `ARCHITECTURE.md`；里程碑目标与顺序来自 `PRACTICE_PLAN.md` |
| Downstream target | 先提供足以观察真实 Turn 的本地交互面，再验证最小 Harness 在真实仓库上的迁移性、回答质量和具体瓶颈 |
| Current exit condition | 学习者用真实 Provider 完成同 Session 两次提问，观察实时事件、工具详情、回答和空闲退出；持久场景再确认恢复动作先于新 Session Trace |
| Post-exit disposition | 先实施并走查 M4.0，再按小型业务仓库、大型 C++/混合仓库、Codex workspace 顺序执行压力测试 |

## Phase

`verification / M4.0 local observability interaction surface`

M1-M3 主线已完成并经学习者走查接受。过去的实现、验收和设计取舍见只用于追溯的 [M1-M3 Recap](M1-M3_RECAP.md)；当前已实现能力及验证入口见 [Capability Index](capabilities/README.md)。

M4 是真实仓库压力测试，不是在没有证据时扩展产品形态。现有 `ask` 和事后 `trace` 无法让学习者在运行中把交互效果与控制面进展对应起来；同一进程连续提问和第二个 Trace 消费者的进入条件已经发生。因此先增加 M4.0 这一受限启用切片，随后再开始 M4.1。C++ C2 的一次真实 Trace 曾使用 6 个 Step、13 个工具调用，已经暴露上下文增长与工具预算压力，但单个样本不足以决定默认值或新适配器。

## Current action

当前唯一推荐动作是：

> 由学习者执行 M4.0 交互走查：在 TUI 中连续提出两个相关问题，核对实时控制时间线和按需工具详情，再用持久 Thread 验证恢复可见性。

M4.0 是混合切片：事件时机、观察失败、内容可见性和生命周期交互属于控制面，终端渲染属于机械实现。TUI 只消费 Agent 和 store 的投影，不拥有 History、Thread 或生命周期。M4.1 的仓库、问题、已知事实和失败判据仍需在 M4.0 走查后由学习者确认。

## Current gate

| 决定或交付物 | 状态 | 阻塞范围 | 解除条件 |
| --- | --- | --- | --- |
| M4.0a 实时观察边界 | `implemented` | — | 等待时机、事件顺序、投递失败隔离和工具详情边界已通过确定性测试 |
| M4.0b 薄 TUI | `walkthrough` | M4.1 | 学习者完成真实交互与恢复走查并确认结果 |
| M4.1 熟悉的小型业务仓库 | `blocked` | M4.2 | M4.0 走查通过，并固定仓库、问题、预期证据、Trace 观察点和失败判据 |

`blocked` 表示当前切片存在明确前置条件；`deferred` 表示触发条件尚未发生，后续 Agent 不得提前展开。

## Deferred decisions

这些问题仍可能影响后续工作，但当前没有足够证据或前置条件：

| 问题 | 当前方向 | 进入条件 |
| --- | --- | --- |
| OpenAI API 接入 | DeepSeek 仍是首个真实 Provider；不把 ChatGPT/Codex 登录当作 API 凭据 | 具备独立 OpenAI API key 与计费，并出现验证第二 Provider 的明确学习目标 |
| Provider 实时活性与恢复策略 | M4.0 只校正 Harness 等待阈值事件的实时呈现；底层仍依赖 read timeout 和 Harness 总期限，不把阈值事件解释为 Provider 失活 | M4 出现可复现的 Provider 活性诊断缺口，或主动开启取消/重试专题 |
| 工具调用总预算初值 | CLI 的 16 仍是验证值，不是稳定产品默认值 | 收集一批真实 Provider 样本；最迟在 M4 大仓库验证时复核 |
| 工具并行执行 | 当前只接受 `max_parallel_tool_calls = 1` | Future study 5 被学习者主动开启，并先固定取消传播、并发安全、提交顺序和竞态测试 |

本文件只保存仍会影响下一动作的过程事实。决定被接受后写回对应稳定文档；结束态过程材料迁入明确的 traceback-only recap，不在这里累积聊天式历史。
