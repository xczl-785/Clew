# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前教学与实现工作的唯一过程状态入口 |
| State | `awaiting-review` |
| Truth sources | 稳定行为来自 `BEHAVIOR_CONTRACT.md`；模块责任来自 `ARCHITECTURE.md`；里程碑顺序来自 `PRACTICE_PLAN.md` |
| Downstream target | 学习者评审准备里程碑 M0 的 fixture 与正常事件剧本 |
| Exit condition | M0 获得确认，且首个代码里程碑 M1 的阻塞决定均已关闭 |
| Post-exit disposition | 更新为 M1 的当前状态；保留本文件作为持续状态入口，不保留过期检查点列表 |

## Phase

`docs-first / pre-implementation`

目录边界、稳定行为契约和实践顺序已经建立。Cargo 工程与运行代码尚不存在。

## Current action

当前唯一推荐动作是：

> 评审 [fixture repositories](../tests/fixtures/repositories/README.md) 中的两个微型代码库、问题、标准答案和 `search → read → answer` 事件剧本。

在这项评审结束前，不进入首个代码里程碑 M1，不设计完整接口集合，也不初始化 Cargo 工程。

## Completed

- 确定项目是独立的通用代码库理解 Agent，而不是 Codex 专用工具。
- 建立六个模块的责任目录，以及集成测试和 fixture 目录。
- 建立 Mission、Behavior Contract、Architecture、Practice Plan 和 Codex Relationship 的文档边界。
- 将 Agent 固定启动集收敛为 `AGENTS.md` 与本文件，其余文档按任务读取。
- 建立 Rust/C++ 两个确定性 fixture 的文件树、问题、预期证据和正常事件剧本候选。

## Accepted decisions

- 与 `D:\Program\codex` 保持工程和版本控制独立。
- 第一版为非交互 CLI，只提供 `list_files`、`search_text`、`read_file` 三个只读工具。
- 第一版先使用 ScriptedModel 和 fixture repository，不接真实模型。
- 默认实现语言为 Rust，目标代码库保持语言无关。
- 第一阶段不使用高层 Agent 编排框架。

## Gate board

| 决定或交付物 | 状态 | 阻塞范围 | 解除条件 |
| --- | --- | --- | --- |
| M0 fixture 文件树、问题与标准答案 | `awaiting-review` | M0 完成 | 学习者确认场景能代表入口追踪、干扰符号和证据不足 |
| 正常闭环完整事件序列 | `awaiting-review` | M0 完成、M1 测试 | 学习者确认每个 Step 的输入、Call、Output 与断言 |
| 第一批领域 ID 和最小接口 | `blocked` | M1 | M0 完成后提出小型类型草案并确认 |
| 路径安全策略、默认排除项与输出上限 | `blocked` | M1 repository/tools 实现 | 给出推荐值、反例和测试后由学习者确认 |
| Tool Output/Error 与多调用规则 | `blocked` | M1 agent/tools/history 实现 | 固定最小结构、串行失败规则和因果断言 |
| Cargo package 名和第一批依赖 | `blocked` | M1 初始化 | 结合已确认接口给出最小依赖清单并确认 |
| 是否初始化独立 Git 仓库 | `awaiting-decision` | 不阻塞行为设计 | 开始 M1 前决定；推荐初始化独立 Git |

`blocked` 在这里表示有明确前置条件，不能由后续 Agent 自行补全，不表示项目陷入故障。

## Deferred decisions

以下问题不阻塞 M0，也不应混入当前评审：

| 问题 | 推荐方向 | 进入何时决定 |
| --- | --- | --- |
| 同一进程是否连续输入多个问题 | 第一版单次问答；领域语义不封死多 Turn | M1 CLI 设计 |
| 历史是否立即写入 JSONL | 第一版内存，M3 再持久化 | M1 History 契约 |
| `search_text` 使用库还是调用 `rg` | 第一版库实现，后续把 `rg` 作为适配器 | M1 工具设计 |
| 符号链接全部拒绝还是解析后复验 | 优先解析后复验，但必须先固定跨平台反例 | M1 repository 设计 |

本文件只保存仍会影响下一动作的过程事实。决定被接受后，应写回对应稳定文档；过期状态直接替换，不追加聊天式历史。
