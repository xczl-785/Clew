# Practice Plan

本文件保存实践组织方式、专题推进顺序和研究候选，不决定当前是否开工。当前状态与进入条件只看 [STATUS](STATUS.md)，分工与确认流程以 [工作区 WORKFLOW](../../WORKFLOW.md) 为准。

## 已收口的模型接入生命周期

本轮已由用户确认通过，现行操作见[接入指南](guides/model-service-testing.md#接入管理与配置生效时机)，行为归[模型服务契约](contracts/MODEL_SERVICE_CONTRACT.md#接入生命周期与按轮刷新)，当前能力见[MS-021](capabilities/model-services.md#ms-021-接入生命周期与按轮采用)。[原方案](archive/model-access-lifecycle-plan.md)只保留依据与L0–L3历史顺序，[交付记录](archive/2026-11-09-model-access-lifecycle-delivery.md#用户验收与收口)保存测试、安装与验收范围；不再按原切片开工。

## 官方接入与Responses扩展

用户选择官方接入扩展、明确OpenCode Go必须支持，并已确认SDK自动确定协议、Custom保留Chat/Responses选择。源于[协议求证](research/2026-11-09-model-protocol-evidence.md)及[厂商候选](research/2026-11-09-provider-expansion-proposal.md)；完整选型与影响面见[接入评估](research/2026-11-09-sdk-integration-assessment.md)，行为、职责、旧逻辑处置及P0–P5退出条件见[渐进计划](practice/model-provider-expansion-plan.md)。按用户要求先P0脏基线归档，再P1协议选择与DeepSeek闭环；计划不授权清理未知改动、批量迁移旧profile或默认调用真实模型。当前是否开工仍只看STATUS。

## MCP 旧会话与多协议

实施顺序为旧会话兼容、原生声明能力和缓存验证、缺少原生追加能力时的稳定入口。场景与验收见 [MCP 后续计划](practice/cba-mcp-integration-plan.md#旧会话和多协议的后续计划)。

## 已交付的三级权限、命令策略与审批界面

本专题基于0009权限/执行和0008编码能力演进，产品体验已确认通过，范围及保留边界见[收口记录](archive/closed/2026-11-06-permission-approval-ui.md)。现行行为归权限/持久/界面契约，操作入口见[审批指南](guides/permission-approval.md)；三份原阶段计划与固定版本调查归[权限历史包](archive/permissions/README.md)，不再按P0–P5或P1–P4重新开工。原P5理解复核及独立平台/模型专项见[Deferred](DEFERRED.md#权限审批专项验证与理解复核)，不以产品通过替代全部教学义务。

## World State机制与已完成的Skills接入

来源为用户对S22-D的机制层重定向：先独立梳理World State真实职责、上下文基线与生命周期，再做Skills接入。机制参考见[问题简述](research/2026-11-05-world-state-mechanism.md)，原渐进阶段见[实施计划](practice/world-state-plan.md)。World State技术交付后用户已明确启动Skills，参考对照及完整行为见[Skills同步调查](archive/skills/2026-11-05-skills-sync.md)，用户已接受后的架构边界与四阶段实施见[渐进计划](archive/skills/skills-sync-plan.md)；当前动作与各主题验收仍只看[STATUS](STATUS.md)。Skills完整S22-D范围已实施并于2026-11-05经用户验收关闭，原调查与计划归档；不自动启动其他Skills延期项，也不扩大为World State独立专题全部验收。

## 已结束的公开资料搜索与网页读取

来源为用户要求补齐编码Agent的公开资料研究能力，用户已确认验证通过并收口，见[验收盘点](archive/closed/2026-11-05-web-retrieval.md)。原[P0–P3计划](archive/web-retrieval/implementation-plan.md)及[固定版本比较](archive/web-retrieval/2026-11-05-web-retrieval-comparison.md)保留来源与取舍，不作为待执行队列。现行行为见[契约](contracts/WEB_RETRIEVAL_CONTRACT.md)；未来增强和验证由[Deferred](DEFERRED.md#网络服务质量额度与来源完整性增强)独立维护，Skills S22-D及网络治理未随本专题启动。

## 已结束的权限与受限执行（0009）

本地已确认范围的闭环、权限一致性迁移及生命周期验收已收口，见[回顾与边界](archive/2026-11-02-permission-practice-closure.md)。原[实施计划](archive/2026-10-29-permission-implementation-plan.md)和[固定版本提案](archive/2026-10-29-permission-execution-proposal.md)仅保留来源与取舍，不再按旧切片启动工作。现行行为见[权限契约](contracts/PERMISSION_EXECUTION_CONTRACT.md)，当前能力见[受限命令](capabilities/restricted-commands.md)。原实践不包含审批；后来新增的三档与命令策略已按上方专题独立交付，不改变0009原验收边界。

## 已结束的编码能力实践（0008）

来源为关联Codex的[0008任务书](../../../codex/docs/learning/practice/0008-coding-agent-integration.md)。任务是将读取理解能力扩展到局部修改代码、运行检查和解释结果；主线顺序为009验收后进入008，编号不表示执行顺序。

本地008已收口，见[实践结果](archive/2026-11-02-coding-practice-closure.md)。现行行为归[编辑契约](contracts/EDITING_CONTRACT.md)，实现入口见[编辑能力](capabilities/coding-edits.md)；[008原计划](archive/coding-integration-plan.md)保留复用apply_patch、单Call多文件和Turn累计差异的来源与渐进依据。后续Delete/Move、长命令续接和多Agent编码分别有独立交付记录；尚未交付的范围及重开条件由[DEFERRED](DEFERRED.md)拥有，不按原计划重新开工。审批不是原008的完成前置；后续审批接入已独立交付，来源与剩余验证见上方专题。

## 已结束的 Skills 实践（0007）

来源为关联 Codex 学习仓库 `docs/learning/practice/0007-skills-integration-lab.md`，对照版本和已确认范围见[历史功能比较](archive/skills/skills-scope-comparison.md)。本地接入、输入交互与后续公共消息体验已由用户结束；[收口记录](archive/2026-10-27-skills-practice-closure.md)保留原阶段计划与验收边界，当前能力见[Skills](capabilities/skills-local-packages.md)，未实现增强见[延期登记](SKILLS_DEFERRED.md)。不得从原计划重新启动已完成阶段。

## 已完成的日志专题

L0–L5 的原推进顺序与选型依据保留于[历史计划](archive/logging-implementation-plan.md)。当前能力见[本地诊断](capabilities/local-diagnostics.md)，运行参数以[日志契约](contracts/LOGGING_CONTRACT.md)为准；不再按原候选计划启动实施。

## 从学习进入实践

1. 学习者从已安排的 Codex 学习中选择一个具体机制与应用场景。
2. 固定正常路径、拒绝或失败路径，以及可观察的验收结果。
3. 判断是否改变工程目标、宿主权限边界、生命周期或历史语义；需要改变时先更新其唯一事实来源。
4. 实现一个可解释切片，用确定性测试证明控制面，再按需要选择真实仓库验证。
5. 学习者确认理解后更新能力文档，封存过程材料。

不要求重新学习已有 M1–M4 机制，也不把历史评测缺口自动转成新切片的前置门禁。是否复用旧样本取决于新机制的验证需要。

## 实验来源与推进顺序

上游是 Codex 仓库的 `docs/learning/practice/`，本地进度仍只由 [STATUS](STATUS.md) 管理。下表区分上游实验、本地扩展和条件性方向；上游文档中旧的 prepared 状态不覆盖本地完成事实。

| 内容 | 来源与定位 |
| --- | --- |
| 0001：CodebaseAgent 基础 Harness | 上游 `0001-codebase-study-agent.md` |
| 0002：权限与沙箱 | 上游 `0002-permission-sandbox-lab.md`，目标为独立 PermissionSandboxLab，不是本工程待加功能 |
| 0003：持久恢复与自动压缩 | 上游 `0003-context-history-recovery-lab.md`，包含 A/B 两部分 |
| 0004：取消传播与部分完成状态 | 上游 `0004-cancellation-propagation-lab.md` 及 `materials/0004-cancellation-acceptance.md`；本地 A 主要承接这一任务 |
| 0004-B/C：模型及压缩请求重试 | 实践区增加的切片，不是上游 0004 的原始要求 |
| 0004-D：同一 Call 工具自动重试 | 实践区候选；需要真实、可分类、安全重复且值得自动处理的故障依据 |
| 0004-E：重新提问与恢复后继续 | 实践区验收分组，与上游 0003/0004 恢复要求重叠；并入 0004 收尾，不作为独立开发切片 |
| 0005：有界并行工具调度 | 上游 `0005-bounded-parallel-tool-scheduling-lab.md` 及对应 acceptance 材料；原 M0 输入与阶段证据见 [0005 收束记录](archive/2026-09-29-practice-0005-closure.md)，当前状态以 STATUS 为准 |
| 0006：Subagent 委派、通信与生命周期 | 上游 [实践入口](../../../codex/docs/learning/practice/0006-subagent-lifecycle-lab.md)及[验收材料](../../../codex/docs/learning/practice/materials/0006-subagent-lifecycle-acceptance.md)；目标为本工程，当前准备与实施状态以 STATUS 为准 |

本地 A–E 分组可追溯至提交 `1dede2b`；仅据文档与提交无法确认当时由学习者还是 Agent 首先提出，不推断提议者。详细来源核对和阶段结果见 [0004 收束记录](archive/2026-09-28-practice-0004-closure.md)。

## 实践 0004 的验收组织

先按上游 C1–C9 核对取消传播、已完成结果保护、未完成 Call 唯一收口、迟到结果隔离和持久恢复。已经启用的本地 B/C 重试机制另行验证请求分类、总期限、退避取消以及候选返回后的提交边界。恢复不重放旧 Call，新提问创建新 Turn，旧事实保留。

缺少需求依据的工具自动重试不构成关闭前置；E 复用已有继续与恢复测试，发现实际缺口才补充。测试证据满足且既有控制语义经过学习者复核后，封存结果并更新 STATUS，不因切片编号添加功能。

0004、0005 的完成证据由 [CLOSED](archive/closed/README.md) 与对应归档提供，不从旧推进顺序重新激活。独立权限实验与本工程0009接入分开管理；已结束结果见上方对应章节。

## 实践 0006 的组织

已确认的本地行为由[Subagent契约](contracts/SUBAGENT_CONTRACT.md)拥有，原[M1](archive/subagents/M1-plan.md)、[M2](archive/subagents/M2-plan.md)、[M3](archive/subagents/M3-plan.md)、[M4](archive/subagents/M4-plan.md)计划已归档，保留各阶段场景与取舍，不作为新的待实施队列。每个M阶段结合software-architecture核对目标、所有者、边界和风险，形成一份渐进计划；内部增量不递归建立计划或审批关卡。交付与测试事实见[阶段记录](archive/2026-10-22-subagent-delivery.md)，当前动作只由STATUS决定。

上游资料位于与 AgentLab 同级的 Codex 学习仓库；上述相对链接依赖这一目录布局，其他机器按 `docs/learning/practice/` 路径定位资料。上游拥有学习目标与验收输入，本工程拥有已确认的行为契约、实现、测试证据和当前状态，不复制一套上游资料。

按 M0 行为设计 → M0.5 单 Agent Queue/Steer → M1 创建与独立执行 → M2 通信与结果闭环 → M3 中断、后续任务与关闭 → M4 恢复与收口推进。M0.5 属于 0006，不另起实践编号。先验证公共运行中输入机制，再建立父方与直接子方的闭环，用两个子方验证结果归属和容量；复用公共 Agent 循环、只读绑定、历史、取消与恢复能力。多层递归、A2A、远程调度及跨重启自动继续协作不属于基础验收。

M2分为消息/连续执行、结果/协调工具、日常接入三个增量，场景和架构选择见[M2渐进式计划](archive/subagents/M2-plan.md)。followup在M2完成正常追加与收尾接续，M3补中断后的再次派工；不重复建立另一套触发机制。

M3分为运行时控制闭环、模型工具与完整交付两个增量，见[M3渐进式计划](archive/subagents/M3-plan.md)。中断保留身份及容量，关闭完成驱动收口后释放容量；中断请求与关闭等待都不改写公共Agent的取消和迟到工具结果语义。

Subagent 属于 Harness 的跨 Agent 控制面扩展：身份与状态归属、消息可见性、任务触发、结果关联、取消传播和恢复语义需要学习者理解。按工作区 WORKFLOW，已有设计表达与已确认决定直接复用，仅对当前切片尚未确定的行为取舍补充表达与复核；不要求学习者重做完整方案或参与每个实现细节。Rust 类型、同步原语、序列化和测试脚手架由 Agent 完成并解释。

上游验收材料中的忙时派工、父Turn取消影响、邮箱持久化与通知重投等选择，已有本地决定写入协作契约；不要从上游旧开放项重新推导为待决。后续新场景仍须区分参考事实与本地选择，以确定性证据核对后更新所属契约。

### M0.5 来源与现行责任

单 Agent Queue/Steer 的原阶段 A–E、输入展示两阶段方案及设计时源码基线已归入[原实施计划](archive/2026-10-21-steer-implementation-plan.md)。实施结果与验证限制见[交付记录](archive/2026-10-21-steer-delivery-and-experience.md)，固定版本机制差异见[Codex 对照](archive/2026-10-21-steer-codex-comparison.md)。

现行运行中输入与收尾语义由 [Turn 控制契约](contracts/TURN_CONTROL_CONTRACT.md)拥有；启动、Queue、取消后合并重提和显示由 [界面契约](contracts/INTERFACE_CONTRACT.md)拥有；类型和状态责任由 [架构](architecture/ARCHITECTURE.md)拥有。本文件不再维护另一套行为矩阵或实施检查清单。

## 实践区工程改进

工程改进需独立记录来源与启动依据，不自动视为学习区分发任务。手动压缩、恢复诊断等可追溯至上游 0003 的可选方向；精确 tokenizer、系统化摘要质量评估不属于其必做范围。架构治理来源见本地 [架构健康审核](archive/2026-09-22-architecture-health-review.md)。实际候选与启动条件仅由 [DEFERRED](DEFERRED.md) 管理。

## 保留的设计原则

- 工程目标与权限边界：由 [MISSION](MISSION.md) 与 [BEHAVIOR_CONTRACT](contracts/BEHAVIOR_CONTRACT.md) 拥有。
- 工具与 Harness 的隔离、可替换接口和状态责任：由 [ARCHITECTURE](architecture/ARCHITECTURE.md) 拥有。
- 能力是否已经实现及回归影响面：由 [Capability Index](capabilities/README.md) 路由。
- 取消、权限、沙盒等控制面沿用学习者表达语义、Agent 对抗审查与实现、学习者复核的闭环。

## 历史入口

原里程碑顺序与验收标准保存在 [M0–M4 历史计划](archive/M0-M4_PRACTICE_PLAN.md)，实际阶段结果保存在 [阶段总结](archive/2026-09-07-stage-closure.md)。它们只用于追溯，不决定当前任务。
