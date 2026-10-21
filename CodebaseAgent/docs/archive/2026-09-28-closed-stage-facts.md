# 0003–0004 阶段关闭事实快照

本文件封存文档清理前 STATUS 中的关闭记录，保留学习者复核、历史验证范围和实现提交等追溯信息。状态为 closed / traceback-only；这里的“当前”“本轮”沿用原记录语境，不指导下一步工作。实时状态以 [STATUS](../STATUS.md) 为准；本轮 TUI 手动测试仍由学习者反馈，不能用此前 A 阶段走查替代。

## Closed

### Practice 0004：取消传播与本地重试扩展

无界面验收与文档收尾完成。原始取消任务 C1–C9 的证据映射、实践区 B/C 扩展来源、D 延期和 E 合并决定见 [0004 收束记录](2026-09-28-practice-0004-closure.md)。新增测试覆盖提交后的真实成功／失败保护、工具启动前取消、重复取消和观察者投递失败；取消专项 9 项通过，跳过已知 Windows 符号链接权限用例后完整离线回归通过。没有修改运行时代码或调用真实 Provider。

本轮 TUI 手动测试明确交由学习者执行，未宣称已通过；既有 TUI 自动化单元测试在无界面回归中执行。后续手动反馈若暴露缺陷，再按事实修正。

### Practice 0004-C：压缩模型请求重试

学习者已复核：候选返回后不再因校验或提交失败重发；提交前取消可丢弃候选，写入开始后先处理结果；持久化失败停止原 Session，重新打开按有效 checkpoint 或此前事实恢复，不自动重做旧请求，新 Turn 可触发新压缩。摘要语义纠错不在范围内。

实现与测试已提交并推送为 `e4919df`。自动压缩专项 13 项、模型重试 10 项、取消 7 项及库单元 19 项通过；跳过已知 Windows 符号链接权限项后完整离线回归通过，格式和差异检查通过。未调用真实 Provider。自动 checkpoint 写入失败的直接注入已覆盖，部分 I/O 损坏仍属 Deferred。稳定规则与证据见 [压缩请求重试契约](../contracts/TURN_CONTROL_CONTRACT.md#compaction-request-retry)和 [AR-013](../capabilities/agent-runtime.md#ar-013-inline-automatic-compaction-is-bounded-and-durable)。

### Practice 0004-B：同一 Step 的模型请求重试

Agent 对同一请求仅在速率限制或明确临时性的服务端／传输故障时重试，生产入口最多尝试 3 次，1 秒起始倍增退避，共享 300 秒总期限；取消阻止后续尝试，完整响应进入提交路径后不再重发。确定性专项测试及离线完整回归通过（跳过已知 Windows 符号链接权限项）。学习者明确免除手动测试；当前行为和证据见 [Turn 控制契约](../contracts/TURN_CONTROL_CONTRACT.md#model-request-retry)与 [agent-runtime](../capabilities/agent-runtime.md#ar-015-model-retry-stays-within-one-step-and-one-deadline)。

### Practice 0004-A：协作式取消与遗留工具管理

模型、压缩及执行中工具均可响应 Turn 取消；已完成、中止结果未确认和未启动跳过分别形成真实的配对 Output，迟到结果不改写事实。同一 Session 的遗留只读任务受容量上限约束，新 Call 在容量耗尽时明确失败。TUI 用 `Esc` 取消、`Ctrl+C` 退出。确定性证据见 `tests/turn_cancellation.rs`、`src/tui.rs` 的输入测试和 [agent-runtime](../capabilities/agent-runtime.md)；跳过 Windows 缺少符号链接权限的既知用例后，`cargo test --offline` 完整回归通过。学习者已认可控制语义并完成真实 TUI 走查。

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

- [M1–M4 阶段收束](2026-09-07-stage-closure.md)；
- [上下文计量、摘要质量与历史规模验证快照](2026-09-21-context-calibration.md)；
- [归档索引](README.md)；
- [当前能力索引](../capabilities/README.md)。

### 2026-09-22 架构健康审核

审核未发现需要全局非功能性重构的依据。3 项低成本问题和 3 项不依赖 0004 的结构治理均已完成；轻量复核未发现阻塞问题，两个非阻塞证据增强已按启动条件进入 Deferred。完整证据、实施顺序和关闭结果见 [架构健康审核与整改清单](2026-09-22-architecture-health-review.md)。


## 后续实践边界

- 学习区 0004 原始范围是取消传播；模型与压缩请求重试是实践区扩展，来源见 PRACTICE_PLAN；
- 有界并行工具调度是学习区正式安排的 0005，本对话不启动，下一对话由学习者明确开始；
- Fork/Revert 完整语义、向量记忆、history search、数据库迁移和分布式一致性不属于 0003；
- 上述主题只有在学习者明确选择后才能成为 Active，不能因与 0003 技术相关而回填进 0003。
