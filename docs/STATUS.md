# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前教学、设计与实现工作的唯一过程状态入口 |
| State | `m4.1-scenario-design-ready` |
| Truth sources | 协作闭环来自 `WORKFLOW.md`；稳定行为来自 `BEHAVIOR_CONTRACT.md`；模块责任来自 `ARCHITECTURE.md`；里程碑目标与顺序来自 `PRACTICE_PLAN.md` |
| Downstream target | 先提供足以观察真实 Turn 的本地交互面，再验证最小 Harness 在真实仓库上的迁移性、回答质量和具体瓶颈 |
| Current exit condition | 固定一个熟悉的小型业务仓库、一个需要跨文件证据的问题、已知事实、Trace 观察点和失败判据 |
| Post-exit disposition | 执行 M4.1 压力测试并复盘具体瓶颈，再进入大型 C++/混合仓库 |

## Phase

`design / M4.1 familiar small business repository`

M1-M3 主线已完成并经学习者走查接受。过去的实现、验收和设计取舍见只用于追溯的 [M1-M3 Recap](M1-M3_RECAP.md)；当前已实现能力及验证入口见 [Capability Index](capabilities/README.md)。

M4 是真实仓库压力测试，不是在没有证据时扩展产品形态。M4.0 已由学习者用真实 Provider 完成同 Session 连续交互、Conversation 滚动和持久 Thread 恢复走查；恢复后的模型可见 History 生效，新 Session 与恢复动作也可见。C++ C2 的一次真实 Trace 曾使用 6 个 Step、13 个工具调用，已经暴露上下文增长与工具预算压力，但单个样本不足以决定默认值或新适配器。

实际走查暴露的启动、Thread 文件管理和基础滚动阻碍已通过托管 TUI 外壳处理：无参数启动绑定当前目录并先显示空白页，会话状态保存在平台应用数据目录，可用本地 slash 命令按当前 workspace 新建、列出、切换和确认删除；Conversation 无需切换焦点即可翻页并支持鼠标区域滚动和底部自动跟随。该优化不改变 M4.1 的证据目标，也未引入 Git、CodeGraph 或 LSP 适配器。

## Current action

当前唯一推荐动作是：

> 为 M4.1 固定一个熟悉的小型业务仓库、一个需要跨文件证据的问题、已知事实、Trace 观察点和失败判据。

M4.1 只收集最小 Harness 在真实小型业务仓库中的回答质量、证据路径和 Trace 瓶颈，不提前实现新适配器。仓库、问题和预期事实由学习者选择；Agent 负责把它们整理成可复现的场景与失败判据。

## Current gate

| 决定或交付物 | 状态 | 阻塞范围 | 解除条件 |
| --- | --- | --- | --- |
| M4.0a 实时观察边界 | `completed` | — | 等待时机、事件顺序、投递失败隔离和工具详情边界已通过确定性测试 |
| M4.0b 薄 TUI | `completed` | — | 学习者已完成真实交互、Conversation 滚动与持久 Thread 恢复走查 |
| M4.1 熟悉的小型业务仓库 | `design-ready` | M4.2 | 固定仓库、问题、预期证据、Trace 观察点和失败判据后执行压力测试 |

`blocked` 表示当前切片存在明确前置条件；`deferred` 表示触发条件尚未发生，后续 Agent 不得提前展开。

## Deferred decisions

这些问题仍可能影响后续工作，但当前没有足够证据或前置条件：

| 问题 | 当前方向 | 进入条件 |
| --- | --- | --- |
| OpenAI API 接入 | DeepSeek 仍是首个真实 Provider；不把 ChatGPT/Codex 登录当作 API 凭据 | 具备独立 OpenAI API key 与计费，并出现验证第二 Provider 的明确学习目标 |
| Provider 实时活性与恢复策略 | M4.0 只校正 Harness 等待阈值事件的实时呈现；底层仍依赖 read timeout 和 Harness 总期限，不把阈值事件解释为 Provider 失活 | M4 出现可复现的 Provider 活性诊断缺口，或主动开启取消/重试专题 |
| 工具调用总预算初值 | CLI 的 16 仍是验证值，不是稳定产品默认值 | 收集一批真实 Provider 样本；最迟在 M4 大仓库验证时复核 |
| 工具并行执行 | 当前只接受 `max_parallel_tool_calls = 1` | Future study 5 被学习者主动开启，并先固定取消传播、并发安全、提交顺序和竞态测试 |
| TUI 历史浏览与高级交互 | 当前恢复只展示模型可见 History 数量、新 SessionId 和恢复动作，不把旧对话正文复制进当前 Conversation；当前 Session 已支持输入态免切换翻页、全局首尾跳转、鼠标区域滚动和底部自动跟随 | M4 压力测试结束后集中复盘 TUI，或历史不可回看成为实际走查阻碍时，统一设计只读历史分区、折叠、滚动条拖动和其他高级交互 |

本文件只保存仍会影响下一动作的过程事实。决定被接受后写回对应稳定文档；结束态过程材料迁入明确的 traceback-only recap，不在这里累积聊天式历史。
