# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前教学、设计与实现工作的唯一过程状态入口 |
| State | `stage-review / m4-validation-open` |
| Truth sources | 协作闭环来自 `WORKFLOW.md`；稳定行为来自 `BEHAVIOR_CONTRACT.md`；模块责任来自 `ARCHITECTURE.md`；里程碑目标与顺序来自 `PRACTICE_PLAN.md` |
| Downstream target | 先提供足以观察真实 Turn 的本地交互面，再验证最小 Harness 在真实仓库上的迁移性、回答质量和具体瓶颈 |
| Current exit condition | 与学习者核对阶段预期、实际证据、设计修正与未完成验证，确定带入后续学习和实践的问题 |
| Post-exit disposition | 已接受结论回写对应契约或计划；复盘记录封存。M4 未完成验证保持显式开放，不自动进入 M5/M6 |

## Phase

`review / implementation checkpoint`

M1-M3 主线已完成并经学习者走查接受。过去的实现、验收和设计取舍见只用于追溯的 [M1-M3 Recap](M1-M3_RECAP.md)；当前已实现能力及验证入口见 [Capability Index](capabilities/README.md)。

M4.0 已完成学习者走查；次数门禁修正与文件发现改进已完成实现和确定性验证。本轮实现、测试边界及文档治理处理见 [验证快照](archive/2026-09-07-harness-file-discovery.md)。快照只归档历史事实，未关闭下方的真实验证门禁。

用户要求提交推送后开始阶段复盘。当前记录尚未包含改进后的真实测试结果，也没有 M4.1-M4.3 全部验收的证据；本次按实现检查点复盘，不视为整个 M4 结项。

## Current action

当前唯一推荐动作是：

> 开始阶段复盘：先核对预期与实际，补充学习者最新真实测试结果，再讨论次数边界、文件发现和工具替换的设计收获；为后续行动明确负责人及复查条件。

复盘输入由 Agent 整理实现与测试证据，学习者补充真实测试结果和掌握程度。复查点为本次复盘确认时；真实验证缺口需在后续 M4 走查补证，或由学习者明确调整范围后回写计划，不静默删除门禁。

## Current gate

| 决定或交付物 | 状态 | 阻塞范围 | 解除条件 |
| --- | --- | --- | --- |
| M4.0a 实时观察边界 | `completed` | — | 等待时机、事件顺序、投递失败隔离和工具详情边界已通过确定性测试 |
| M4.0b 薄 TUI | `completed` | — | 学习者已完成真实交互、Conversation 滚动与持久 Thread 恢复走查 |
| M4.1 次数门禁修正 | `walkthrough-pending` | M4.1 标准场景 | 用户走查修正后的真实交互，并解释上下文容量是临时能力边界 |
| M4.1 文件发现改进 | `walkthrough-pending` | M4.1 标准场景 | 用户核对文件发现、分页和工具替换边界；真实样本检查证据获取效率 |
| M4.1 熟悉的小型业务仓库 | `design-ready` | M4.2 | 固定仓库、问题、预期证据、Trace 观察点和失败判据后执行压力测试 |

`blocked` 表示当前切片存在明确前置条件；`deferred` 表示触发条件尚未发生，后续 Agent 不得提前展开。

## Deferred decisions

这些问题仍可能影响后续工作，但当前没有足够证据或前置条件：

| 问题 | 当前方向 | 进入条件 |
| --- | --- | --- |
| OpenAI API 接入 | DeepSeek 仍是首个真实 Provider；不把 ChatGPT/Codex 登录当作 API 凭据 | 具备独立 OpenAI API key 与计费，并出现验证第二 Provider 的明确学习目标 |
| Provider 实时活性与恢复策略 | M4.0 只校正 Harness 等待阈值事件的实时呈现；底层仍依赖 read timeout 和 Harness 总期限，不把阈值事件解释为 Provider 失活 | M4 出现可复现的 Provider 活性诊断缺口，或主动开启取消/重试专题 |
| Provider 上下文计量、窗口校准与自动压缩 | 次数门禁已移除；临时通过独立 ContextLimit 对完整规范请求 JSON 使用 256 KiB 字节门禁，超限在请求前失败。尚无真实 token 估算、输出预留或自动压缩；不把任意字节值标成“100 万 token” | 真实样本触及临时门禁、Provider 更早拒绝上下文，或主动开启上下文管理专题；届时依据 Provider tokenizer/usage、实际窗口和输出预留校准并设计自动压缩 |
| 工具并行执行 | 当前只接受 `max_parallel_tool_calls = 1` | Future study 5 被学习者主动开启，并先固定取消传播、并发安全、提交顺序和竞态测试 |
| TUI 历史浏览与高级交互 | 当前恢复只展示模型可见 History 数量、新 SessionId 和恢复动作，不把旧对话正文复制进当前 Conversation；当前 Session 已支持输入态免切换翻页、全局首尾跳转、鼠标区域滚动和底部自动跟随 | M4 压力测试结束后集中复盘 TUI，或历史不可回看成为实际走查阻碍时，统一设计只读历史分区、折叠、滚动条拖动和其他高级交互 |

本文件只保存仍会影响下一动作的过程事实。决定被接受后写回对应稳定文档；结束态过程材料迁入明确的 traceback-only recap，不在这里累积聊天式历史。
