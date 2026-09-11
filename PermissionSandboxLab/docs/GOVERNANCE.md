# 文档治理闭环（2026-09-11）

角色：本轮治理结果；状态 closed，ended-lifecycle-asset / process-closed。依据为用户指令、工程 AGENTS/README、工作区 WORKFLOW、已接受行为和 6857f1d 的 M2 收尾。消费者为接手者；入口与生命周期标注落地并静态检查后退出，本文保留追溯，不作为新任务源。

## 扫描边界与权威

覆盖工程根 README/AGENTS、configs 入口、docs 全部活动 Markdown；枚举 evidence 的 11 份输出以及 history 的旧快照子树。history/README 已声明追溯边界，未把原文中的旧链接作为活动路由。生成物 target、.lab、个人配置不承载文档权威，不读取其运行数据；src/tests 仅为已核对的行为依据，不重跑未变化的代码测试。

工程范围没有 .codegraph，未建立索引。外部仅核验当前引用目标的存在，不展开兄弟工程或更改 Codex 文档。归属依现有规则：AGENTS/WORKFLOW 管协作，STATUS 管当前推进，DESIGN 管当前机制，EXPERIMENTS 管证据；研究和阶段报告不覆盖这些职责。

## 主题闭环

| 主题 | Bucket | 状态 | 处理与条件 |
| --- | --- | --- | --- |
| STATUS 混有旧控制面记录和能力/测试清单 | auto-fix | fixed-now | 原字节保存为 history/status-m2-closeout-6857f1d.md.txt；活动状态只留阶段、下一动作和边界，指向机制/证据所有者 |
| 源码参考中的旧“下一切片”可能重开重试支线 | safe-isolation | safe-isolated | 执行重试旧建议标 closed，保留原文；持久规则模式差异明确仅在用户另选切片时处理 |
| 研究报告已吸收但仍有暂停和提问 | safe-isolation | safe-isolated | 标记已结束，接受行为回指 DESIGN，阶段回指 STATUS；新研究需新问题，不复活旧提案 |
| M2_CLOSEOUT 同时承载已完成证据与未执行 M3 输入 | auto-fix | fixed-now | 保留活动入口，补来源、消费者、退出条件；M3 结果写回后才结束入口准备角色 |
| DESIGN 仍称无否定子路径，流程图漏内部重试 | auto-fix | fixed-now | 按已实现 denied 与有界重试补齐说明和图，不改变行为契约 |
| CUSTOM_SCENARIOS 称否定规则尚未支持 | auto-fix | fixed-now | 修正为已支持独立 denied；真实执行仍不由 Fake 承担 |
| EXPERIMENTS 旧复核动作及参考文档旧测试总数 | auto-fix | fixed-now | 旧证据不再发起任务；当前数量统一由 EXPERIMENTS 提供 |
| 根导航直接暴露旧治理复盘 | safe-isolation | safe-isolated | 根导航改为文档/历史入口，旧 REVIEW 保留日期与 closed 角色，不改写旧结论 |
| docs 根部多种角色无统一导航 | auto-fix | fixed-now | 新增 docs/README 分类全部文档与子树，阅读顺序独立于 M3 工作主题 |
| 外部契约/学习账本与本地阶段不同步 | safe-isolation | deferred-with-condition | 现有 AGENTS 已指定本地状态优先；本轮不改外部仓库。需跨仓同步时由用户明确授权并核对外部入口后处理 |
| 历史原始输出与状态快照需保真 | auto-fix | fixed-now | 原 11 份 trace 不改写；新状态快照与 6857f1d 字节比较，旧快照保持既有追溯边界 |

没有新增需要用户裁决的权威冲突；未删除研究、阶段输入或历史证据。safe-isolated 项保留的生命周期说明是明确的处置记录，不等待无期限清理；只在相应文档重新获得明确活动职责时更新角色。

## 过程契约

| 资产 | 状态 / 来源 | 消费者与退出条件 | 退出后 |
| --- | --- | --- | --- |
| STATUS | working；用户取舍、DESIGN、EXPERIMENTS | 当前执行者；每个切片完成即替换唯一下一动作，整个实验交付后关闭 | 保留最终状态，旧过程进入追溯 |
| EXPERIMENTS/evidence | working 的索引、已完成运行证据；测试及原始输出 | 验收和 M3 执行者；本实验验证交付完成 | 保留证据，不将旧运行当作新验证 |
| M2_CLOSEOUT | working；M2 实现/验证及已确认取舍 | M3 执行者；真实结果和边界写回 STATUS/EXPERIMENTS | 阶段参考证据 |
| RETRY_ARCHITECTURE_RESEARCH | closed；源码/官方资料和学习者决定 | DESIGN/EXPERIMENTS 已吸收本轮选定行为与证据 | 研究追溯，未选建议不构成待办 |
| REVIEW / GOVERNANCE | closed；各次治理及核验 | 入口与文档所有者，治理修复已落地 | 治理追溯 |
| history/ | closed；对应提交原文 | 仅追溯，无活动门槛 | 保留原字节 |

验证范围：活动 Markdown 本地相对链接、标题片段、Git 空白检查、快照字节与证据未改写检查。在线来源仅保留已有引用，本轮不宣称重新核实其时效。

实际结果：17 份 Markdown、144 个本地链接/标题片段检查，0 错误；状态快照与 6857f1d 提交字节完全一致；原 evidence 与旧历史快照无差异；git diff --check 通过。纯文档治理未改动运行逻辑，未重复运行代码测试。
