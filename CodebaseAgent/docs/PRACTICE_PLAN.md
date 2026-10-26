# Practice Plan

本文件保存实践组织方式、专题推进顺序和研究候选，不决定当前是否开工。当前状态与进入条件只看 [STATUS](STATUS.md)，分工与确认流程以 [工作区 WORKFLOW](../../WORKFLOW.md) 为准。

## Skills 输入交互改进（2026-10-26）

用户已授权连续实施：输入 `$` 筛选候选，选中后可见引用与身份共同属于草稿，提交时复验并加载正文。原运行时、压缩、显式失败停止与 Deferred 边界保持不变。

1. 输入框引用与身份：整体插入/删除、提交及失败恢复，保护同名身份不被替换。
2. `$` 候选：过滤、上下选择、Tab/Enter 插入而不发送、Esc 关闭，紧凑展示名称/描述及消歧信息。
3. 生命周期与入口：多引用、粘贴、Queue/Steer/恢复；`/skills` 使用交互入口，保留启用/禁用和刷新能力，消除独立隐藏选择。
4. 集中验证：回归、Codex 差异复核、日常安装、文档和用户体验；技术验证不代替体验验收。

每阶段必要测试并按可交付增量本地提交，第 2、4 阶段集中轻量复核，不自动推送。主方负责集成，独立编辑器、候选与生命周期任务由 gpt-6.1-sol / medium 分工，共享文件错开。实现前走查正常选择、删除后提交、同名包与文件失效：可见引用是选择所有者，提交快照只服务当前输入；失效仍停止采样。未发现需要扩大运行时或持久格式的阻塞问题。

不扩展通用 `@`、插件、图标元信息、远端来源或监听体系。初估 3.5–6 人日等效工作量，非执行时间承诺。

## 已完成的日志专题

L0–L5 的原推进顺序与选型依据保留于[历史计划](archive/logging-implementation-plan.md)。当前能力见[本地诊断](capabilities/local-diagnostics.md)，运行参数以[日志契约](contracts/LOGGING_CONTRACT.md)为准；不再按原候选计划启动实施。

## 从学习进入实践

1. 学习者从已安排的 Codex 学习中选择一个具体机制与应用场景。
2. 固定正常路径、拒绝或失败路径，以及可观察的验收结果。
3. 判断是否改变只读目标、安全边界、生命周期或历史语义；需要改变时先更新其唯一事实来源。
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

0004、0005 的完成证据由 STATUS 的 Closed 与对应归档提供，不从旧推进顺序重新激活。权限沙箱在独立工程推进，不混入本工程。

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

工程改进需独立记录来源与启动依据，不自动视为学习区分发任务。手动压缩、恢复诊断等可追溯至上游 0003 的可选方向；精确 tokenizer、系统化摘要质量评估不属于其必做范围。架构治理来源见本地 [架构健康审核](archive/2026-09-22-architecture-health-review.md)。实际候选与启动条件仅由 STATUS 的 Deferred 管理。

## 保留的设计原则

- 工程目标与只读约束：由 [MISSION](MISSION.md) 与 [BEHAVIOR_CONTRACT](contracts/BEHAVIOR_CONTRACT.md) 拥有。
- 工具与 Harness 的隔离、可替换接口和状态责任：由 [ARCHITECTURE](architecture/ARCHITECTURE.md) 拥有。
- 能力是否已经实现及回归影响面：由 [Capability Index](capabilities/README.md) 路由。
- 取消、权限、沙盒等控制面沿用学习者表达语义、Agent 对抗审查与实现、学习者复核的闭环。

## 历史入口

原里程碑顺序与验收标准保存在 [M0–M4 历史计划](archive/M0-M4_PRACTICE_PLAN.md)，实际阶段结果保存在 [阶段总结](archive/2026-09-07-stage-closure.md)。它们只用于追溯，不决定当前任务。
