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
| State | `closed / practice-0004-headless` |
| Active | 无；0004 无界面验收与文档收尾完成 |
| Recommended action | 本对话结束；TUI 手动测试由学习者执行，反馈若暴露问题再修正；0005 在下一对话明确启动 |
| Truth sources | 当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 学习区正式实践 0005：有界并行工具调度；本对话不启动 |
| Exit condition | 本轮 Agent 负责的无界面验证与收尾已完成，证据见下方阶段记录 |
| Open decision | 无待定控制面设计；本轮 TUI 手动验收结果由学习者补充 |

日常运行入口为 `cargo cba <repository-path>`。默认使用 1M context window、64K 输出预留和 800K 自动压缩阈值；仅在显式传入 `--debug-compact` 时使用 64K/4K/50K 验收 profile。运行方式属于已实现能力，不构成当前活动切片。

## Active

当前无活动实现切片。0004-E 已并入阶段验收，不再作为独立开发切片；0004-D 保持有条件延期，不阻塞阶段关闭。学习者已完成既有控制语义复核，本轮仅增强测试证据和整理文档，没有新增运行时行为。0005 留到下一对话。

重新开始工作时，只激活一个主题，并在实现前补齐：

1. 代表性正常、失败和边界场景；
2. 可观察的退出条件；
3. 对应稳定事实来源和预计写回位置；
4. 必要的对抗性审查结论。

未满足以上条件的想法只能进入 Deferred，不得以“顺手优化”绕过启动门禁。

## Deferred

Deferred 不是待办清单。每个主题都必须说明当前为何不做，以及什么事实会使它重新进入 Active。没有启动条件的想法不在本文长期保留。

### 0004-D：同一 Call 的工具自动重试

当前四个只读工具尚无已确认、可复现且值得自动重试的临时故障场景。已有失败 Output 返回模型、由模型决定新 Call 的路径可用；`RepositoryError::Io(ErrorKind)` 在工具层被简化为 `Io`，只说明未来重试可能需要保留分类，不能作为现在实现重试的需求依据。此前提出的整个 Call 重试或局部续做均未被采纳为实现决定。

对照证据：本地 Codex `f3c3fe7` 的 `tools/registry.rs::handle_any_tool` 单次分发，`tools/parallel.rs::failure_response` 将普通非致命错误配回原 Call；`tools/orchestrator.rs` 的沙箱拒绝后重试属于专用权限机制。此次核对未发现通用工具自动重试或遍历断点恢复；结论不覆盖外部工具内部实现。

启动条件：出现可复现的临时工具故障，能够明确分类、确认上次执行已结束且可安全重复，并证明在同一 Call 内自动重试比交回模型处理更合适。届时再确定重试单位、次数、总期限、取消、尝试记录和唯一最终 Output，不将所有 I/O、执行结果不明或容量不足统一归为可重试。

### 架构治理证据增强

| 主题 | 当前结论 | 启动条件 |
| --- | --- | --- |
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

### Practice 0004：取消传播与本地重试扩展

无界面验收与文档收尾完成。原始取消任务 C1–C9 的证据映射、实践区 B/C 扩展来源、D 延期和 E 合并决定见 [0004 收束记录](archive/2026-09-28-practice-0004-closure.md)。新增测试覆盖提交后的真实成功／失败保护、工具启动前取消、重复取消和观察者投递失败；取消专项 9 项通过，跳过已知 Windows 符号链接权限用例后完整离线回归通过。没有修改运行时代码或调用真实 Provider。

本轮 TUI 手动测试明确交由学习者执行，未宣称已通过；既有 TUI 自动化单元测试在无界面回归中执行。后续手动反馈若暴露缺陷，再按事实修正。

### Practice 0004-C：压缩模型请求重试

学习者已复核：候选返回后不再因校验或提交失败重发；提交前取消可丢弃候选，写入开始后先处理结果；持久化失败停止原 Session，重新打开按有效 checkpoint 或此前事实恢复，不自动重做旧请求，新 Turn 可触发新压缩。摘要语义纠错不在范围内。

实现与测试已提交并推送为 `e4919df`。自动压缩专项 13 项、模型重试 10 项、取消 7 项及库单元 19 项通过；跳过已知 Windows 符号链接权限项后完整离线回归通过，格式和差异检查通过。未调用真实 Provider。自动 checkpoint 写入失败的直接注入已覆盖，部分 I/O 损坏仍属 Deferred。稳定规则与证据见 [压缩请求重试契约](TURN_CONTROL_CONTRACT.md#compaction-request-retry)和 [AR-013](capabilities/agent-runtime.md#ar-013-inline-automatic-compaction-is-bounded-and-durable)。

### Practice 0004-B：同一 Step 的模型请求重试

Agent 对同一请求仅在速率限制或明确临时性的服务端／传输故障时重试，生产入口最多尝试 3 次，1 秒起始倍增退避，共享 300 秒总期限；取消阻止后续尝试，完整响应进入提交路径后不再重发。确定性专项测试及离线完整回归通过（跳过已知 Windows 符号链接权限项）。学习者明确免除手动测试；当前行为和证据见 [Turn 控制契约](TURN_CONTROL_CONTRACT.md#model-request-retry)与 [agent-runtime](capabilities/agent-runtime.md#ar-015-model-retry-stays-within-one-step-and-one-deadline)。

### Practice 0004-A：协作式取消与遗留工具管理

模型、压缩及执行中工具均可响应 Turn 取消；已完成、中止结果未确认和未启动跳过分别形成真实的配对 Output，迟到结果不改写事实。同一 Session 的遗留只读任务受容量上限约束，新 Call 在容量耗尽时明确失败。TUI 用 `Esc` 取消、`Ctrl+C` 退出。确定性证据见 `tests/turn_cancellation.rs`、`src/tui.rs` 的输入测试和 [agent-runtime](capabilities/agent-runtime.md)；跳过 Windows 缺少符号链接权限的既知用例后，`cargo test --offline` 完整回归通过。学习者已认可控制语义并完成真实 TUI 走查。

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

- 学习区 0004 原始范围是取消传播；模型与压缩请求重试是实践区扩展，来源见 PRACTICE_PLAN；
- 有界并行工具调度是学习区正式安排的 0005，本对话不启动，下一对话由学习者明确开始；
- Fork/Revert 完整语义、向量记忆、history search、数据库迁移和分布式一致性不属于 0003；
- 上述主题只有在学习者明确选择后才能成为 Active，不能因与 0003 技术相关而回填进 0003。
