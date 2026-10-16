# Documentation Guide

本目录把稳定目标、当前过程状态、协作方式、行为契约、架构和实践计划分开保存。这里是职责索引，不是另一条强制阅读链；Agent 的任务路由以 CodebaseAgent 工程根目录的 [AGENTS.md](../AGENTS.md) 为准。

## 权威边界

| 文档 | 唯一职责 | 何时读取 | 何时更新 |
| --- | --- | --- | --- |
| [MISSION.md](MISSION.md) | 长期结果、约束和非目标 | 判断项目范围与方向时 | 目标或范围真正改变时 |
| [STATUS.md](STATUS.md) | 当前阶段、唯一推荐动作、门禁和开放决定；按 Active / Deferred / Closed 管理主题 | 每次开始工作时 | 工作流状态、主题生命周期或开放决定变化后 |
| [工作区 WORKFLOW.md](../../WORKFLOW.md) | 共用的分工、对抗性审查和迭代闭环；本目录同名文件仅为迁移入口 | 参与设计、实现或接替工作时 | 共用协作方式变化时，在工作区根目录更新 |
| [BEHAVIOR_CONTRACT.md](BEHAVIOR_CONTRACT.md) | 行为契约总入口、核心循环、不变量与跨领域终态；路由到各主题契约 | 实现或评审行为时，从这里定位相关领域 | 行为契约经确认后变化时，更新唯一所属文件与入口链接 |
| [TURN_CONTROL_CONTRACT.md](TURN_CONTROL_CONTRACT.md) | Turn 取消、同一 Step 模型重试与压缩请求重试 | 修改取消或尝试控制时 | 相应行为经确认后变化时 |
| [PERSISTENCE_CONTRACT.md](PERSISTENCE_CONTRACT.md) | Thread 持久事实、恢复与自动压缩 | 修改持久或上下文恢复行为时 | 相应行为经确认后变化时 |
| [REPOSITORY_CONTRACT.md](REPOSITORY_CONTRACT.md) | 只读工具与仓库安全边界 | 修改仓库工具或安全规则时 | 相应行为经确认后变化时 |
| [MODEL_SERVICE_CONTRACT.md](MODEL_SERVICE_CONTRACT.md) | 接入配置、选择、认证、思考续接、目录与记忆的稳定规则 | 修改模型接入时 | 已确认接入行为改变时 |
| [INTERFACE_CONTRACT.md](INTERFACE_CONTRACT.md) | CLI/TUI 的可见行为、错误呈现与 Trace | 修改对外视图或观测时 | 相应行为经确认后变化时 |
| [ARCHITECTURE.md](ARCHITECTURE.md) | 模块所有权、依赖和设计理由 | 判断类型归属与依赖时 | 责任边界变化时 |
| [PRACTICE_PLAN.md](PRACTICE_PLAN.md) | 实验来源、学习顺序和实践组织 | 确认任务来源或安排实施顺序时 | 来源映射或计划调整时 |
| [CODEX_RELATIONSHIP.md](CODEX_RELATIONSHIP.md) | 与 Codex 的独立性和对照方式 | 只在涉及 Codex 时 | 两个工程的关系变化时 |
| [capabilities/README.md](capabilities/README.md) | 当前已实现能力、入口、证据和变更影响面的路由索引 | 判断工程现在能做什么或修改影响面时 | 已验证能力增加、删除或行为改变时 |
| [archive/README.md](archive/README.md) | 有截止点的历史事实与验证快照 | 追溯实现、验证或治理来源时 | 新记录单独归档；不得替代当前门禁 |
| [model-service-testing.md](model-service-testing.md) | 当前接入操作、人工验收步骤与记录方式 | 配置、切换或验证模型时 | 用户操作实际改变时；结束样本归archive |

fixture 的文件树、问题、标准答案和事件剧本与测试数据放在 [tests/fixtures/repositories/README.md](../tests/fixtures/repositories/README.md)，避免把可执行测试规格混入长期项目目标。

`src/prompts/compact.md` 是运行时压缩请求使用的提示词资产，属于实现输入，不是 Agent 工作指令或阶段计划；修改时按持久与压缩契约验证。源码和测试旁的 Markdown 按其运行时或测试用途读取，不自动提升为项目规则。

能力文档描述“代码现在已经实现并验证了什么”，必须引用实现和测试证据；`BEHAVIOR_CONTRACT.md` 路由到各行为领域的唯一契约，`ARCHITECTURE.md` 仍拥有责任边界，`STATUS.md` 仍拥有进行中的工作和未确认决定。

## 文档分类与阅读路径

| 分类 | 资产 | 生命周期与使用方式 |
| --- | --- | --- |
| 稳定规则（global-asset） | MISSION、WORKFLOW、行为契约总入口及各主题契约、ARCHITECTURE、CODEX_RELATIONSHIP | 按问题查阅其唯一职责，不随阶段结束归档 |
| 入口与方法（global-asset） | 根 README/AGENTS、本索引、PRACTICE_PLAN | 分别负责使用、任务路由、分类、重新进入实践的方法；不复制当前状态 |
| 当前过程（current-active-asset） | STATUS | 唯一启停与门禁入口；Active 只容纳单一当前切片，Deferred 必须有启动条件，Closed 只保留结论与证据入口，不持续累积流水 |
| 接入调查依据（proposal-asset） | [SIWC兼容性调查](proposals/siwc-integration.md) | 官方SDK与协议证据、现有不兼容点及架构建议；不是当前能力或已接受方案，启停和方案选择只看STATUS |
| 接入设计提案（proposal-asset） | [SIWC连接与使用方案](proposals/siwc-connection-plan.md) | 用户交互、连接生命周期、变更责任和实施切片；待确认语义不自动成为生产契约，当前动作只看STATUS |
| 隔离实验行为基线（proposal-asset） | [SIWC跨语言行为基线](proposals/siwc-port-behavior.md) | 固定Pi抽离边界、可观察语义、对照验收与差异；不代替生产契约，当前动作仍归STATUS |
| 接入方案依据（ended-lifecycle-asset） | [错误诊断](proposals/model-access-diagnostics.md)、[目录资料补全](proposals/model-catalog-enrichment.md) | 保留分片设计、调查日期与验收来源，traceback-only；不作为当前实施计划或能力说明。当前规则查契约、证据查capabilities，未启动候选及其条件只看STATUS的Deferred |
| 能力证据（global-asset） | capabilities/README 及各能力文档 | 当前可运行能力与回归影响面；按索引读取一份，不替代行为契约 |
| 测试规格（global-asset） | tests/fixtures/repositories/README | 可执行 fixture 的事实和问题剧本；保留在测试数据旁，不作为阶段中间文档归档 |
| 操作（global-asset） | model-service-testing | 当前用户流程与人工验收方法；不维护历史样本或下一轮任务 |
| 已结束方案/调研（ended-lifecycle-asset） | [最初接入评估](proposals/model-service-integration.md)、[管理目标方案](proposals/model-service-management.md)、[思考校准](proposals/reasoning-controls-calibration.md) | 保留设计取舍与当时证据，traceback-only；方案已被后续实现/契约吸收，早期限制不代表当前能力。下一步只看STATUS |
| 历史渲染（ended-lifecycle-asset） | [assets/model-service](assets/model-service/README.md) | 旧模型菜单的TestBackend样本；不是当前选择器规格。新布局事实由界面契约与当前测试拥有 |
| 历史材料（ended-lifecycle-asset） | archive/ 下的旧计划、recap、快照、阶段总结 | closed / traceback-only；按 archive 索引查询，不从中获取当前指令 |

通常从 STATUS 确认是否开工，再按本索引或 AGENTS 进入单一事实来源；只有追溯时进入 archive。稳定文档按职责归类即可，不为目录整齐额外迁移并制造重定向文件。

模型接入的阅读链为STATUS → 按需查MODEL_SERVICE_CONTRACT/INTERFACE_CONTRACT或model-service-testing → capabilities中的对应证据。当前已完成范围、下一项建议与启动条件只在STATUS维护；验收与真实样本集中在[阶段归档](archive/2026-10-10-model-access-closure.md)。

工程内另有用户要求独立管理的UI改造任务，其本地入口和任务状态保留原管理边界，不并入本索引，也不从近期接入验收推定其所有阶段关闭。测试fixture、运行时prompt和本地临时导出按各自资产职责使用，不升级为项目指令。共用工作流只有AgentLab根目录WORKFLOW，本目录同名文件仍为迁移入口。

## 独立体验专题

[跨模型续接渐进计划](proposals/context-handoff-plan.md)定义实施阶段、分工与静态验收边界；进度只看STATUS。

[跨模型续接架构方案](proposals/context-handoff-design.md)说明现有代码的责任边界、请求投影建议、既有门禁处置及验收场景；不是已接受契约或已有能力。

[同一会话跨模型续接调研](proposals/context-handoff-research.md)保存固定版本的软件对照、信息损失分析与候选方案；仅作设计依据，不替代STATUS的实施决定或正式行为契约。

[对话区域体验](proposals/conversation-experience/README.md)保存用户单独提出的体验探索、候选交互与调研证据；从专题主文进入，按需阅读三家 CLI 比较和 Codex 渲染框架。推荐不等于已接受决定，该专题不替代 STATUS 的实施启停、正式契约或已有能力说明。

## 当前不创建的文档

- `DEVELOPMENT.md`：当前开发入口已由 README、AGENTS 和 capability 文档覆盖；出现面向外部贡献者且无法由现有入口承载的稳定开发流程时再创建。
- `CONTRIBUTING.md`：当前是个人学习工程，没有独立贡献流程。
- `SECURITY.md`：第一版安全约束已由行为契约拥有；对外发布或增加写工具后再建立。
- ADR 目录：等多个已接受决定需要长期追踪时再建立。
- API Reference：当前没有独立公共库消费者；出现需要跨实现版本依赖的公共 API 使用方时再建立。

文档应从当前视角说明有效结论，不保存聊天流水。当前状态不得复制到其他文档形成第二事实来源；recap 只保存已经结束的生命周期，并必须显式标为 traceback-only。
