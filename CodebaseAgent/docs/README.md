# Documentation Guide

本目录把稳定目标、当前过程状态、协作方式、行为契约、架构和实践计划分开保存。这里是职责索引，不是另一条强制阅读链；Agent 的任务路由以 CodebaseAgent 工程根目录的 [AGENTS.md](../AGENTS.md) 为准。

## 权威边界

模型保存位置与维护见[本地数据指南](guides/local-data.md)，现行规则见[模型服务契约](contracts/MODEL_SERVICE_CONTRACT.md)，职责见[模型接入架构](architecture/model-access.md)。state/cache拆分与`.cba`根已由用户验收，原计划及OpenCode固定版本调研归[Archive](archive/model-access-storage-plan.md)，不再作为待确认或实施入口；跨平台凭据后端由[Deferred](DEFERRED.md#非windows受保护凭据后端)独立维护。

Subagent只读协作界面现行入口见[TUI能力](capabilities/tui-conversation.md#子方协作只读查看)，数据与执行边界见[协作契约](contracts/SUBAGENT_CONTRACT.md#界面与证据)。本轮已由用户确认完成，见[验收记录](archive/2026-11-10-subagent-collaboration-ui-delivery.md#用户验收与收口)；原实施计划归Archive，不再作为待做入口。

权限现行入口：[执行契约](contracts/PERMISSION_EXECUTION_CONTRACT.md)、[界面契约](contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)、[操作指南](guides/permission-approval.md)、[命令能力](capabilities/restricted-commands.md)和[TUI能力](capabilities/tui-conversation.md)。体验通过及证据见[收口记录](archive/closed/2026-11-06-permission-approval-ui.md)，原计划、固定版本调查和旧H5归[历史包](archive/permissions/README.md)。全局设置/范围外增强和独立专项仍由[Deferred](DEFERRED.md#三级权限审批的范围外增强)维护，不从旧计划重开已交付机制。

Skills 现行入口：[接入契约](contracts/SKILLS_CONTRACT.md)、[已实现能力](capabilities/skills-local-packages.md)、[延期登记](SKILLS_DEFERRED.md)。S14/S22-D已由用户验收关闭，结果见[交付收口](archive/2026-11-05-skills-sync-delivery.md#用户验收与收口)；固定 Codex 比较、已完成的同步计划/调研与压缩取舍归[历史包](archive/skills/README.md)，不再承担推进入口；当前动作仍只看 STATUS。

网页检索现行入口：[行为契约](contracts/WEB_RETRIEVAL_CONTRACT.md)、[已实现能力](capabilities/web-retrieval.md)。已验收范围及固定证据见[收口记录](archive/closed/2026-11-05-web-retrieval.md)，原计划和调研归[历史包](archive/web-retrieval/README.md)；后续增强、专项验证与能力扩展由[Deferred](DEFERRED.md#网络服务质量额度与来源完整性增强)维护，不从旧计划重新开工。

| 文档 | 唯一职责 | 何时读取 | 何时更新 |
| --- | --- | --- | --- |
| [MISSION.md](MISSION.md) | 长期结果、约束和非目标 | 判断项目范围与方向时 | 目标或范围真正改变时 |
| [STATUS.md](STATUS.md) | 当前阶段、唯一推荐动作、门禁和 Active 主题 | 每次开始工作时 | 工作流状态或主题生命周期变化后 |
| [DEFERRED.md](DEFERRED.md) | 延期主题、延期理由与重新启动条件；不记录当前活动切片 | 评估是否重开某个延期专题时 | 延期范围、启动条件或依赖变化时 |
| [本地数据与维护](guides/local-data.md) | 当前保存位置、备份/凭据边界和Windows搬移、重置脚本用法 | 定位数据、清缓存、搬移或重置接入前 | 路径布局或维护脚本实际行为变化时 |
| [桌面与应用宿主](architecture/desktop.md) · [本机 App Server](capabilities/app-server-stdio.md) | 桌面与 Rust 宿主的责任、请求及观察边界 | 修改桌面接线或对照 TUI 时 | 职责或已交付接口变化时 |
| [会话任务结构与主动压缩渐进计划](practice/session-task-compaction-plan.md) | 先调整现有任务结构、再接独立压缩的职责、阶段与验收；当前状态归STATUS | 推进普通任务结构调整或主动压缩时 | 方案、阶段依赖或验收边界变化时 |
| [显式命令规则与持久前缀授权](research/2026-11-10-explicit-command-rules.md) | 固定Codex规则体系、CBA裁剪与设计待决边界；延期条件归Deferred | 评估命令规则、持久授权或Full拒绝体验时 | 新证据或已选范围改变对照结论时 |
| [工作区 WORKFLOW.md](../../WORKFLOW.md) | 共用的分工、对抗性审查和迭代闭环；本目录同名文件仅为迁移入口 | 参与设计、实现或接替工作时 | 共用协作方式变化时，在工作区根目录更新 |
| [BEHAVIOR_CONTRACT.md](contracts/BEHAVIOR_CONTRACT.md) | 行为契约总入口、核心循环、不变量与跨领域终态；路由到各主题契约 | 实现或评审行为时，从这里定位相关领域 | 行为契约经确认后变化时，更新唯一所属文件与入口链接 |
| [TURN_CONTROL_CONTRACT.md](contracts/TURN_CONTROL_CONTRACT.md) | Turn 取消、同一 Step 模型重试与压缩请求重试 | 修改取消或尝试控制时 | 相应行为经确认后变化时 |
| [PERSISTENCE_CONTRACT.md](contracts/PERSISTENCE_CONTRACT.md) | Thread 持久事实、恢复与自动压缩 | 修改持久或上下文恢复行为时 | 相应行为经确认后变化时 |
| [SUBAGENT_CONTRACT.md](contracts/SUBAGENT_CONTRACT.md) | 子方创建、背景、容量、通信与生命周期目标 | 规划或实现协作阶段时 | 已确认协作行为改变时 |
| [PERMISSION_EXECUTION_CONTRACT.md](contracts/PERMISSION_EXECUTION_CONTRACT.md) | 会话有效权限、命令沙盒及执行事实边界 | 修改权限、受限命令或权限生命周期时 | 已确认行为改变时 |
| [permission-approval.md](guides/permission-approval.md) | 三档选择、Thread/进程临时默认范围、人工审批/后台审查与结果查看 | 操作或体验权限审批时 | 权限交互入口变化时 |
| [REPOSITORY_CONTRACT.md](contracts/REPOSITORY_CONTRACT.md) | 只读工具与仓库安全边界 | 修改仓库工具或安全规则时 | 相应行为经确认后变化时 |
| [WEB_RETRIEVAL_CONTRACT.md](contracts/WEB_RETRIEVAL_CONTRACT.md) | 公开搜索、网页正文、Session内存续读/定位及来源 | 修改网页工具、检索服务或页面生命周期时 | 相应行为经确认后变化时 |
| [EDITING_CONTRACT.md](contracts/EDITING_CONTRACT.md) | apply_patch受控写入、多文件实际结果及Turn累计差异 | 修改编辑、差异或对应生命周期时 | 相应行为改变时；当前入口与回归见编辑能力 |
| [MODEL_SERVICE_CONTRACT.md](contracts/MODEL_SERVICE_CONTRACT.md) | 接入配置、选择、认证、目录与记忆的稳定规则 | 修改模型接入时 | 已确认接入行为改变时 |
| [INTERFACE_CONTRACT.md](contracts/INTERFACE_CONTRACT.md) | CLI/TUI 的可见行为与错误呈现 | 修改对外视图或观测时 | 相应行为经确认后变化时 |
| [FILE_REFERENCES_CONTRACT.md](contracts/FILE_REFERENCES_CONTRACT.md) | 输入框文件／目录补全、路径文字与搜索生命周期 | 修改文件引用、候选搜索或输入交付接入时 | 相应行为经确认后变化时 |
| [MODEL_PROTOCOL_CONTRACT.md](contracts/MODEL_PROTOCOL_CONTRACT.md) | 完整响应接受、思考状态与跨协议历史投影 | 修改模型协议或续接时 | 已确认协议行为改变时 |
| [OBSERVABILITY_CONTRACT.md](contracts/OBSERVABILITY_CONTRACT.md) | Trace 生产、作用域、顺序与安全诊断 | 修改运行观察时 | 事件语义经确认后变化时 |
| [internationalization-plan.md](archive/internationalization-plan.md) | 用户已通过的国际化设计基线与原实施组织；现行入口与验证见国际化能力文档 | 追溯国际化设计决定时 | 仅纠正历史事实；现行规则变化更新对应契约/架构 |
| [LOCALIZATION_STANDARD.md](guides/LOCALIZATION_STANDARD.md) | 产品文案的信达雅、术语、终端显示宽度与审校规范 | 创建、翻译或审校产品文本时 | 文案质量要求或语言约定变化时 |
| [ARCHITECTURE.md](architecture/ARCHITECTURE.md) | 模块所有权、依赖和设计理由 | 判断类型归属与依赖时 | 责任边界变化时 |
| [2026-12-03 架构健康度扫描](research/2026-12-03-architecture-health-scan.md) | 固定 `9e76f1b` 的层级、耦合、坏味道及验证缺口评估；建议不是实施排期 | 评估后续维护方向时；先核对源码是否已变化 | 仅纠正此基线的事实；新扫描明确新基线，当前状态仍归 STATUS |
| [LOGGING_CONTRACT.md](contracts/LOGGING_CONTRACT.md) | 日志内容、级别、过滤、存储与故障语义 | 修改诊断记录或后端时 | 稳定日志行为变化时 |
| [LOGGING.md](guides/LOGGING.md) | 日志定位、过滤和退出健康查询方法 | 本地排障时 | 诊断操作入口变化时 |
| [PRACTICE_PLAN.md](PRACTICE_PLAN.md) | 实验来源、学习顺序和实践组织 | 确认任务来源或安排实施顺序时 | 来源映射或计划调整时 |
| [009 收口与历史材料](archive/2026-11-02-permission-practice-closure.md) | 已结束实践的完整链路回顾、验收证据及原提案/计划入口 | 追溯009范围和008可复用基础时 | 仅纠正历史事实；现行权限行为归权限契约 |
| [CODEX_RELATIONSHIP.md](CODEX_RELATIONSHIP.md) | 与 Codex 的独立性和对照方式 | 只在涉及 Codex 时 | 两个工程的关系变化时 |
| [capabilities/README.md](capabilities/README.md) | 当前已实现能力、入口、证据和变更影响面的路由索引 | 判断工程现在能做什么或修改影响面时 | 已验证能力增加、删除或行为改变时 |
| [archive/README.md](archive/README.md) | 有截止点的历史事实与验证快照；已关闭事项摘要见 [CLOSED](archive/closed/README.md) | 追溯实现、验证或治理来源时 | 新记录单独归档；不得替代当前门禁 |
| [model-service-testing.md](guides/model-service-testing.md) | 当前接入操作、人工验收步骤与记录方式 | 配置、切换或验证模型时 | 用户操作实际改变时；结束样本归archive |
| [conversation-testing.md](guides/conversation-testing.md) | 会话目录、搜索、改名、切换和删除的人工检查路径 | 验证会话管理操作时 | 会话操作或检查入口变化时 |
| [subagent-testing.md](guides/subagent-testing.md) | 日常委派、消息、等待和会话收口试用 | 体验已开放的协作闭环时 | 协作操作或验证边界变化时 |
| [开发构建并安装](../README.md#构建并安装日常开发主入口) | 日常构建更新、独立安装及启动工作区选择 | 开发构建或换机器使用时 | 脚本参数、安装或启动规则改变时 |

fixture 的文件树、问题、标准答案和事件剧本与测试数据放在 [tests/fixtures/repositories/README.md](../tests/fixtures/repositories/README.md)，避免把可执行测试规格混入长期项目目标。

`src/prompts/coding.md` 与 `src/prompts/compact.md` 是编译时嵌入的默认编码及压缩提示词，属于实现输入，不是维护工程的 Agent 指令或阶段计划；修改时分别按行为与持久/压缩契约验证。源码和测试旁的 Markdown 按其运行时或测试用途读取，不自动提升为项目规则。

能力文档描述“代码现在已经实现并验证了什么”，必须引用实现和测试证据；`BEHAVIOR_CONTRACT.md` 路由到各行为领域的唯一契约，`ARCHITECTURE.md` 仍拥有责任边界，`STATUS.md` 仍拥有进行中的工作，`DEFERRED.md` 拥有延期主题及重新启动条件。

## 文档分类与阅读路径

| 位置 | 职责与使用方式 |
| --- | --- |
| docs 根目录 | 总入口、目标、当前状态、延期范围、实践来源与 Codex 关系；WORKFLOW 仅为旧入口转址 |
| contracts/ | 必须遵守的行为；从 BEHAVIOR_CONTRACT 进入相关领域，规则只在唯一主题维护 |
| architecture/ | 维护中的系统责任与实现设计；从 ARCHITECTURE 总览进入模型接入、模型协议或交互展示细节，已结束的阶段方案与固定版本调研归 archive |
| guides/ | 操作者的接入、人工验收与排障步骤；不承担实现契约或验证流水 |
| capabilities/ | 当前能力与稳定源码/测试证据；不记录阶段执行、评审或用户验收，相关历史由archive承接 |
| archive/ | 已结束阶段的计划、调研、取舍和验证快照；只用于追溯，不据旧“待办”开启工作 |
| [archive/skills/](archive/skills/README.md) | Skills 固定版本功能对照、原行为方案、压缩取舍与视觉选型样例；现行行为仍由契约和能力文档维护 |
| archive/2026-10-21-steer-*.md | M0.5 原实施计划、交付证据及固定版本 Codex 对照；现行规则仍在主题契约，历史比较不覆盖后续已实施决定 |
| archive/2026-10-21-architecture-*.md | 治理前健康评估、已执行计划与技术交付；评分和旧验证缺口均有日期边界，不作为当前健康结论或新待办 |
| archive/model-access/ | 模型接入、资料补全、诊断、思考与SIWC的历史方案和行为基线 |
| archive/context-handoff/ | 已落地跨协议续接的调研、设计和渐进计划，持久事实与请求投影的选择依据 |
| archive/subagents/ | 已结束M1–M4阶段的原场景、架构取舍与渐进计划；当前行为归协作契约，操作归协作指南 |
| archive/conversation-experience/ | 已结束体验切片的整包设计及固定版本CLI研究；未采纳推荐仍保留为历史候选 |
| [assets/model-service/](assets/model-service/README.md) | 有日期边界的早期菜单渲染样本；README明确其历史用途，不代表当前界面 |
| [assets/conversation-design/](assets/conversation-design/README.md) | 对话视觉方向及保存的生产缓冲对照；说明设计稿、合成样例与原生终端验收的区别 |
| [assets/tui-spacing/](assets/tui-spacing/README.md) | 早期间距基线、实现快照与历史复现脚本；旧展示页已退役，不能覆盖原基线冒充当前界面 |

通常从[STATUS](STATUS.md)确认有无活动切片，再查相关契约与能力。日常配置和验收从[操作流程](guides/model-service-testing.md)进入，会话目录操作见[会话检查](guides/conversation-testing.md)，排障见[日志使用](guides/LOGGING.md)；历史方案、固定外部源码证据与阶段结果统一由[Archive](archive/README.md)路由。文档归档不扩大验收范围，不把未采纳建议变为决定。

工程外层另有独立管理的 UI 改造任务，其本地入口和阶段状态保持原管理边界；P10 的实际终端待验收记录仍由原任务维护，后续界面优化的独立验收不代为关闭它。fixture、运行时 prompt 和本地临时导出仍按各自职责使用，不提升为项目指令。共用工作流唯一所有者为 AgentLab 根目录 WORKFLOW，本目录同名文件仅为迁移入口。

部分调研、实践来源和归档通过相对路径引用 AgentLab 旁的独立 Codex checkout。源码引用指向 `codex/codex-rs/`，学习材料指向 `codex/docs/learning/`。它们用于核对原调研的版本和证据。仅克隆 AgentLab 时，现行契约、能力和操作指南可独立使用；复核外部证据时需取得记录指定的 checkout 和版本。另有历史记录引用本机 `.scratch` 实验产物。 [外部参考边界](CODEX_RELATIONSHIP.md)

## 当前不创建的文档

- `DEVELOPMENT.md`：当前开发入口已由 README、AGENTS 和 capability 文档覆盖；出现面向外部贡献者且无法由现有入口承载的稳定开发流程时再创建。
- `CONTRIBUTING.md`：当前是个人学习工程，没有独立贡献流程。
- `SECURITY.md`：当前读写与执行安全约束已由主题契约拥有；对外发布且需要独立漏洞报告/披露流程时再建立。
- ADR 目录：等多个已接受决定需要长期追踪时再建立。
- API Reference：当前没有独立公共库消费者；出现需要跨实现版本依赖的公共 API 使用方时再建立。

文档应从当前视角说明有效结论，不保存聊天流水。当前状态不得复制到其他文档形成第二事实来源；recap 只保存已经结束的生命周期，并必须显式标为 traceback-only。
