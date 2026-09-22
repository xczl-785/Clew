# Current Status

## 文档职责与边界

本文是 CodebaseAgent **当前工作状态、唯一推荐动作、启动门禁与开放决定**的唯一入口，供学习者和接手 Agent 判断“现在是否应开工，以及应做什么”。

本文只保留三类主题：

- **Active**：已经明确启动、具备退出条件的单一当前切片；
- **Deferred**：现在不做、但有明确启动条件的候选；
- **Closed**：近期完成结论及其权威证据入口。

以下内容不属于本文：

- 长期目标、非目标与产品边界：见 [MISSION](MISSION.md)；
- 稳定行为语义：见 [BEHAVIOR_CONTRACT](BEHAVIOR_CONTRACT.md)；
- 模块责任与依赖方向：见 [ARCHITECTURE](ARCHITECTURE.md)；
- 未来实践主题与学习顺序：见 [PRACTICE_PLAN](PRACTICE_PLAN.md)；
- 当前已实现能力及回归影响面：见 [Capability Index](capabilities/README.md)；
- 已结束阶段的过程、详细验证和历史设计：见 [Archive](archive/README.md)。

状态变化时更新本文；实现细节不得以完成流水的形式持续堆积在这里。

## Current

| 字段 | 当前值 |
| --- | --- |
| State | `closed / practice-0003 / no active slice` |
| Active | 无 |
| Recommended action | 等待学习者明确选择下一实践或满足某个 Deferred 主题的启动条件；不得自动开工 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 学习者与下一位接手 Agent |
| Exit condition | 已满足：实践 0003 核心与已激活扩展完成，确定性证据和学习者复核均已形成 |
| Post-exit disposition | 0003 保持关闭；详细过程与验证只从归档和能力索引追溯 |

日常运行入口为 `cargo cba <repository-path>`。默认使用 1M context window、64K 输出预留和 800K 自动压缩阈值；仅在显式传入 `--debug-compact` 时使用 64K/4K/50K 验收 profile。运行方式属于已实现能力，不构成当前活动切片。

## Active

当前没有活动切片。

重新开始工作时，只激活一个主题，并在实现前补齐：

1. 代表性正常、失败和边界场景；
2. 可观察的退出条件；
3. 对应稳定事实来源和预计写回位置；
4. 必要的对抗性审查结论。

未满足以上条件的想法只能进入 Deferred，不得以“顺手优化”绕过启动门禁。

## Deferred

Deferred 不是待办清单。每个主题都必须说明当前为何不做，以及什么事实会使它重新进入 Active。没有启动条件的想法不在本文长期保留。

### 0003 证据增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 真实 Provider 自动压缩端到端探针 | 确定性测试已覆盖完整控制流，真实 compactor 与 `--debug-compact` 已分别验收；尚缺一次可重复的真实闭环探针 | 更换模型或 profile、真实交互对闭环产生疑问，或学习者明确要求强化线上证据 |
| 系统化摘要质量评测 | 单一虚构样本已覆盖目标、决策、证据、待办、不确定性和失败信息；不足以证明复杂历史的长期保真 | 修改压缩 prompt、模型或 replacement 结构，或真实恢复暴露事实遗漏 |

### 0003 性能与诊断

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 超大历史 TUI 性能与虚拟化 | 500 Turn、5 Session、5 checkpoint 已验证正确性；没有证据表明当前需要分页或虚拟化 | 实际大 Thread 出现可感知卡顿，或学习者明确选择性能基准专题 |
| 恢复修复详情展示 | 时间线已区分 `Interrupted`、`CallOutcomeUnknown`、失败 Turn 和未交付消息；目前没有诊断不足证据 | 真实损坏 Thread 无法凭现有状态定位恢复动作 |
| Session 列表时间信息 | 当前列表已展示 History 数量，并以不可恢复状态标识损坏项；catalog 也已读取文件最近修改时间，但 UI 尚未展示创建或最近活动时间 | Session 数量增长后，仅凭 Thread 标识和 History 数量难以选择目标会话 |

### 0003 交互与适配器增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 显式手动压缩 | 自动压缩和持久 checkpoint 已满足当前需求；手动入口还需定义反馈、失败语义及与活动 Turn 的互斥边界 | 学习者确认存在主动提前压缩的真实工作流 |
| 接近上限时主动新建会话提示 | 已有容量状态和 `/new`；二者尚未形成操作引导 | 自动压缩不适合当前任务，或学习者希望主动隔离主题 |
| 精确 DeepSeek tokenizer | 当前 adapter 估算有意偏保守，真实 Provider usage 是 hybrid 计量锚点；不接受无法证明同构的“伪精确”实现 | 获得与服务端模型版本和 chat template 可验证匹配的官方资产，或保守估算造成不可接受的提前压缩 |

## Closed

### Practice 0003：持久恢复与同 Turn 自动压缩

0003-A 与 0003-B 已完成并通过学习者复核。已交付范围包括：

- 追加式 Thread 持久事实、checkpoint、新 Session 恢复及悬空 Call 不自动重试；
- 同 Turn 自动压缩的成功、请求失败、无有效缩减、缩减后仍超限和崩溃恢复语义；
- 真实 `ModelCompactor`、Provider usage/hybrid token 计量与 adapter 局部保守估算；
- 压缩 Trace、上下文仪表、checkpoint 基线、连续持久时间线及恢复状态投影；
- 中文输入光标、Conversation 鼠标滚动条和显式 `--debug-compact` 验收 profile；
- 真实 token 校准、单样本摘要质量探针，以及 500 Turn/5 Session/5 checkpoint 恢复测试。

当前已知限制不影响关闭结论：Windows 缺少符号链接权限的既知用例未被宣称通过；DeepSeek 请求估算不是精确 tokenizer；真实 Provider 的完整自动压缩闭环尚未形成独立可重复探针。

详细证据与阶段演变：

- [M1–M4 阶段收束](archive/2026-09-07-stage-closure.md)；
- [上下文计量、摘要质量与历史规模验证快照](archive/2026-09-21-context-calibration.md)；
- [归档索引](archive/README.md)；
- [当前能力索引](capabilities/README.md)。

## 后续实践边界

- Provider 通用重试与取消传播属于实践 0004；
- 真正并行工具调度属于实践 0005；
- Fork/Revert 完整语义、向量记忆、history search、数据库迁移和分布式一致性不属于 0003；
- 上述主题只有在学习者明确选择后才能成为 Active，不能因与 0003 技术相关而回填进 0003。
