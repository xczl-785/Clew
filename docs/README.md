# Documentation Guide

本目录把稳定目标、当前过程状态、协作方式、行为契约、架构和实践计划分开保存。这里是职责索引，不是另一条强制阅读链；Agent 的任务路由以根 [AGENTS.md](../AGENTS.md) 为准。

## 权威边界

| 文档 | 唯一职责 | 何时读取 | 何时更新 |
| --- | --- | --- | --- |
| [MISSION.md](MISSION.md) | 长期结果、约束和非目标 | 判断项目范围与方向时 | 目标或范围真正改变时 |
| [STATUS.md](STATUS.md) | 当前阶段、唯一推荐动作、门禁和开放决定 | 每次开始工作时 | 工作流状态或决定变化后 |
| [WORKFLOW.md](WORKFLOW.md) | 学习者与 Agent 的分工、对抗性审查和迭代闭环 | 参与设计、实现或接替工作时 | 长期协作方式变化时 |
| [BEHAVIOR_CONTRACT.md](BEHAVIOR_CONTRACT.md) | 可验证的输入、输出、不变量和失败语义 | 实现或评审行为时 | 行为契约经确认后变化时 |
| [ARCHITECTURE.md](ARCHITECTURE.md) | 模块所有权、依赖和设计理由 | 判断类型归属与依赖时 | 责任边界变化时 |
| [PRACTICE_PLAN.md](PRACTICE_PLAN.md) | 未来里程碑、学习重点和完成标准 | 安排实施顺序时 | 计划调整时 |
| [CODEX_RELATIONSHIP.md](CODEX_RELATIONSHIP.md) | 与 Codex 的独立性和对照方式 | 只在涉及 Codex 时 | 两个工程的关系变化时 |
| [capabilities/README.md](capabilities/README.md) | 当前已实现能力、入口、证据和变更影响面的路由索引 | 判断工程现在能做什么或修改影响面时 | 已验证能力增加、删除或行为改变时 |
| [M1-M3_RECAP.md](M1-M3_RECAP.md) | 已结束 M1-M3 的紧凑回顾与验收追溯 | 复盘过去的设计取舍或验收证据时 | 已关闭；只修复错误，不记录当前状态 |
| [archive/README.md](archive/README.md) | 有截止点的历史事实与验证快照 | 追溯实现、验证或治理来源时 | 新记录单独归档；不得替代当前门禁 |

fixture 的文件树、问题、标准答案和事件剧本与测试数据放在 [tests/fixtures/repositories/README.md](../tests/fixtures/repositories/README.md)，避免把可执行测试规格混入长期项目目标。

能力文档描述“代码现在已经实现并验证了什么”，必须引用实现和测试证据；`BEHAVIOR_CONTRACT.md` 仍拥有要求达到的稳定语义，`ARCHITECTURE.md` 仍拥有责任边界，`STATUS.md` 仍拥有进行中的工作和未确认决定。

## 当前不创建的文档

- `DEVELOPMENT.md`：当前开发入口已由 README、AGENTS 和 capability 文档覆盖；出现面向外部贡献者且无法由现有入口承载的稳定开发流程时再创建。
- `CONTRIBUTING.md`：当前是个人学习工程，没有独立贡献流程。
- `SECURITY.md`：第一版安全约束已由行为契约拥有；对外发布或增加写工具后再建立。
- ADR 目录：等多个已接受决定需要长期追踪时再建立。
- API Reference：当前没有独立公共库消费者；出现需要跨实现版本依赖的公共 API 使用方时再建立。

文档应从当前视角说明有效结论，不保存聊天流水。当前状态不得复制到其他文档形成第二事实来源；recap 只保存已经结束的生命周期，并必须显式标为 traceback-only。
