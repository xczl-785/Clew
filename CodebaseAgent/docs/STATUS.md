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
| State | `active / practice-0004-A / implementation-pending` |
| Active | 实践 0004 的最终目标已重新确认；0004-A 现有实现覆盖模型、压缩等待和同步工具完成后停止，但不满足执行中工具调用可中止的目标 |
| Recommended action | 按已确认的取消与新 Turn 准入契约调整 0004-A 工具执行边界及确定性测试；验证遗留工作隔离、有限容量、容量耗尽的稳定失败和晚到结果不改写事实，学习者复核后再激活 0004-B |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 实践 0004 的实现切片 |
| Exit condition | 模型、压缩和执行中工具均满足已确认的取消契约；已完成、中止未确认、未启动跳过及持久恢复有确定性证据，遗留工作受控；学习者能解释关键控制流与失败边界 |
| Open decision | 0004-A 的执行容量具体上限和清理实现由当前切片设计与测试确定；0004-B 及后续各层的可重试失败分类、次数和总期限逐层确定 |

日常运行入口为 `cargo cba <repository-path>`。默认使用 1M context window、64K 输出预留和 800K 自动压缩阈值；仅在显式传入 `--debug-compact` 时使用 64K/4K/50K 验收 profile。运行方式属于已实现能力，不构成当前活动切片。

## Active

当前活动切片仍是实践 0004-A，但原定“已启动同步工具必须返回后才能取消”的边界已被学习者确认的新目标取代。最终目标及分层顺序见 [PRACTICE_PLAN](PRACTICE_PLAN.md)，可观察语义见 [BEHAVIOR_CONTRACT](BEHAVIOR_CONTRACT.md)：执行中工具调用应可中止；不能确认底层执行结果时如实记录不确定性，已提交事实不回滚。学习者已确认：取消终态提交后可开始新 Turn，仍在运行的只读工作受管理并占用有限容量，容量耗尽时新工具调用明确失败。当前代码尚未实现这一工具中止及遗留执行语义，不能以旧测试通过宣称 0004-A 完成。崩溃后结果未知的旧 Call 仍保持新 Turn 人工重查边界。

现有 0004-A 基线证据：`tests/turn_cancellation.rs` 覆盖模型等待、压缩等待、多 Call 批次、同 Session 继续和恢复不重放；其中工具场景证明的是“第一个同步工具返回后停止”，不是新目标要求的调用中止。`agent::tests::cancellation_terminal_write_failure_stops_the_session_and_recovers_as_interrupted` 覆盖取消终态持久化失败；`tui::tests::input_reader_signals_cancellation_without_waiting_for_the_ui_loop` 覆盖输入读取独立送达。旧实现的 `cargo fmt` 与除 Windows 缺少符号链接权限的既知用例外的 `cargo test --offline` 回归通过；它们不构成新契约的验收。TUI 输入入口已接通 `Ctrl+C`，尚无真实终端人工走查记录。

重新开始工作时，只激活一个主题，并在实现前补齐：

1. 代表性正常、失败和边界场景；
2. 可观察的退出条件；
3. 对应稳定事实来源和预计写回位置；
4. 必要的对抗性审查结论。

未满足以上条件的想法只能进入 Deferred，不得以“顺手优化”绕过启动门禁。

## Deferred

Deferred 不是待办清单。每个主题都必须说明当前为何不做，以及什么事实会使它重新进入 Active。没有启动条件的想法不在本文长期保留。

### 架构治理证据增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 自动 checkpoint 持久化失败注入 | 自动 checkpoint 的实现已显式设置 Session fail-stop，现有成功、崩溃恢复和通用持久化失败路径已覆盖；尚无针对该特例的直接失败注入测试 | 修改 checkpoint 提交顺序或 compactor/store 边界，出现相关回归，或学习者明确选择强化 durability 证据 |
| 部分 I/O 推进失败验证 | 当前测试替身在 append 写入前失败；恢复测试已覆盖无换行尾部和完整坏记录，但未直接模拟 write/flush/sync 中途失败 | 更换 writer、同步策略或存储介质，真实运行出现写入损坏，或准备把 durability 作为独立质量门禁 |

### 后续功能触发

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 组合根收敛 | 正常与托管 TUI 两条装配路径目前尚未出现已知行为漂移 | 出现第二处必须跨入口保持一致的共享策略参数，或两条路径实际产生差异 |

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

### 0003 交互与适配器增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
| 显式手动压缩 | 自动压缩和持久 checkpoint 已满足当前需求；手动入口还需定义反馈、失败语义及与活动 Turn 的互斥边界 | 学习者确认存在主动提前压缩的真实工作流 |
| 精确 DeepSeek tokenizer | 当前 adapter 估算有意偏保守，真实 Provider usage 是 hybrid 计量锚点；不接受无法证明同构的“伪精确”实现 | 获得与服务端模型版本和 chat template 可验证匹配的官方资产，或保守估算造成不可接受的提前压缩 |

## Closed

### AH-03：Thread store 内部分层

`JsonlThreadStore` 继续独占文件、锁、append 与恢复写入；History 重建、恢复作用域校验和 display history 投影已迁入内部 `thread_store::projection` 模块。公共 API、JSONL schema、恢复与展示语义保持不变。

### AH-02：Agent 内部阶段化

`Agent` 继续拥有完整 Turn 生命周期；`run_turn` 内部已提取模型请求准备、成功终态提交、Call batch 提交和工具 Output 提交四个私有阶段。公共 API、Trace、Thread 事件与外部行为保持不变，事实一致性边界集中在提交阶段。

### AH-01：Turn 事实一致性加固

Call batch 与 Output 现在先在候选 History 中校验，再持久化，最后应用到运行态；任一 Thread 写入或同步失败都会使当前 Session 拒绝后续 Turn，必须重新打开 Thread 恢复。失败注入测试覆盖 Call batch 与 Output 不领先 durable facts，既有成功事件顺序保持不变。

### Practice 0003：持久恢复与同 Turn 自动压缩

0003-A 与 0003-B 已完成并通过学习者复核。已交付范围包括：

- 追加式 Thread 持久事实、checkpoint、新 Session 恢复及悬空 Call 不自动重试；
- 同 Turn 自动压缩的成功、请求失败、无有效缩减、缩减后仍超限和崩溃恢复语义；
- 真实 `ModelCompactor`、Provider usage/hybrid token 计量与 adapter 局部保守估算；
- 压缩 Trace、上下文仪表、checkpoint 基线、连续持久时间线及恢复状态投影；
- 中文输入光标、Conversation 鼠标滚动条和显式 `--debug-compact` 验收 profile；
- 接近容量阈值时解释自动压缩与 `/new` 空白会话语义；Session 列表展示最近活动时间；
- 真实 token 校准、单样本摘要质量探针，以及 500 Turn/5 Session/5 checkpoint 恢复测试。

当前已知限制不影响关闭结论：Windows 缺少符号链接权限的既知用例未被宣称通过；DeepSeek 请求估算不是精确 tokenizer；真实 Provider 的完整自动压缩闭环尚未形成独立可重复探针。

详细证据与阶段演变：

- [M1–M4 阶段收束](archive/2026-09-07-stage-closure.md)；
- [上下文计量、摘要质量与历史规模验证快照](archive/2026-09-21-context-calibration.md)；
- [归档索引](archive/README.md)；
- [当前能力索引](capabilities/README.md)。

### 2026-09-22 架构健康审核

审核未发现需要全局非功能性重构的依据。3 项低成本问题和 3 项不依赖 0004 的结构治理均已完成；轻量复核未发现阻塞问题，两个非阻塞证据增强已按启动条件进入 Deferred。完整证据、实施顺序和关闭结果见 [架构健康审核与整改清单](archive/2026-09-22-architecture-health-review.md)。

## 后续实践边界

- Provider 通用重试与取消传播属于实践 0004；
- 真正并行工具调度属于实践 0005；
- Fork/Revert 完整语义、向量记忆、history search、数据库迁移和分布式一致性不属于 0003；
- 上述主题只有在学习者明确选择后才能成为 Active，不能因与 0003 技术相关而回填进 0003。
