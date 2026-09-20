# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前阶段、唯一推荐动作和重新进入实践条件的唯一入口 |
| State | `active / practice-0003-b-inline-auto-compaction` |
| Truth sources | 实践 0003-A；当前源码与测试；稳定目标见 MISSION，行为见 BEHAVIOR_CONTRACT，责任见 ARCHITECTURE |
| Downstream target | 学习者与后续负责持久恢复、checkpoint 和同 Turn 自动压缩实验的 Agent |
| Current exit condition | 同 Turn 自动压缩的成功、请求失败、无有效缩减、缩减后仍超限及崩溃恢复均有确定性证据；生产组合根接入真实模型摘要；学习者能复述控制流和状态责任 |
| Post-exit disposition | 核心复核通过后收口实践 0003；历史重展示等未激活体验优化继续作为候选，不混入当前核心 |

## Current action

已按学习者指令激活实践 0003-A“持久事实、检查点与恢复边界”。静态核对确认已有追加式 Thread 日志、显式 checkpoint、新 Session 恢复、`Interrupted` 与 `CallOutcomeUnknown` 修复符合本阶段目标；未发现需要修改产品实现的缺口。三项高区分度证据已补强：

1. 连续 checkpoint 最终选择最新有效 checkpoint，并只重放其后事实；
2. checkpoint 后已有完整 Turn，退出再恢复时得到 replacement history 加 post-checkpoint Turn；
3. 悬空 Call 恢复时工具执行次数为零。

相关验证：`cargo test --test m3_3_context_compaction --test m3_2_crash_recovery`，15 个测试通过；`cargo fmt --check` 与 `git diff --check` 通过。学习者已正确复述持久日志、最新 checkpoint 投影、新 Session 恢复和悬空 Call 不自动重试的原因，0003-A 已收口。

0003-A 已完成。0003-B 的控制面和确定性第一轮已经完成；学习者随后把真实模型压缩提升为当前核心，历史重展示等 TUI/CLI 候选仍保持未激活。阶段结论与既有测试覆盖仍可追溯至[阶段总结](archive/2026-09-07-stage-closure.md)。

### 0003-B 已确认的控制面草案

- 容量依据：对下一次完整 `ModelRequest` 使用确定性的规范大小计量；达到或超过明确阈值才触发，低于阈值不因“接近”而提前压缩。Provider token 校准不纳入第一轮。
- 成功顺序：确定性 Compactor 生成 replacement history，验证有效缩减且可以容纳，持久化 checkpoint，替换 Session History，原 Turn 继续下一 Step。
- 压缩请求失败：当前 Turn 失败；保留既有持久事实，不写 checkpoint，不替换 History。
- 无有效缩减：以稳定的 `IneffectiveCompaction` 语义终止，不类比为外部副作用未知，也不重复压缩。
- 缩减后仍超限：以稳定的 `ContextLimitExceededAfterCompaction` 语义终止。
- 有界性：第一轮每个容量检查点最多尝试一次自动压缩，不复制 Codex 当前同一 Task 可多次自动压缩的产品策略。
- 持久化原则：CodebaseAgent 延续显式 checkpoint 的“持久事实先于运行投影”；checkpoint 写入失败时不得替换运行态 History。

学习者已确认该草案，并确认“需要下一 Step”由模型返回工具调用后继续 loop 表达；当前简化模型没有额外持久标志位。对抗性审查发现活跃 Turn 内 checkpoint 必须同时调整 Thread store 的校验与重放规则，避免只修改运行循环却生成无法恢复的日志。0003-B 现已激活。

第一轮实现与确定性证据已完成：Agent 在工具结果导致的后续 Step 前执行至多一次 Compactor，拒绝空摘要、无有效缩减和缩减后仍超限，先持久化 checkpoint 再替换运行态 History；Thread store 可以从活跃 Turn checkpoint 后的崩溃中恢复。

真实摘要核心已接入：`ModelCompactor` 保留当前 instructions 与完整 History，追加 Codex 原版压缩 prompt，以空工具列表调用独立 Model，只接受最终文本；CLI、显式 TUI 与托管 TUI 均组装独立 DeepSeek 压缩实例，达到 256 KiB 规范字节硬上限的 80% 时触发。Provider tokenizer 校准和摘要质量评价仍不在当前切片内。

验证证据：`tests/m3_4_auto_compaction.rs` 的 6 个用例覆盖确定性成功、压缩请求失败、无有效缩减、缩减后仍超限，以及真实 Model Compactor 的无工具 prompt 请求和异常 ToolCalls 拒绝；`tests/m3_2_crash_recovery.rs` 覆盖活跃 Turn checkpoint 后崩溃。排除当前 Windows 无符号链接权限用例后的全套测试全部通过，`cargo fmt --check` 与 `git diff --check` 通过。当前唯一推荐动作是由学习者复述 0003-B 的事件序列、状态所有权和失败边界；真实 Provider 线上调用不作为确定性核心证据。

## Active slice boundary

- 0003-A 已完成；0003-B 已激活，当前按测试先行推进确定性 Compactor 与活跃 Turn checkpoint。
- 0003-B 已在确定性压缩替身之外接入真实 DeepSeek 摘要；当前不评价摘要质量，也不把 Provider token 校准或历史展示扩入核心。
- 学习权限或沙盒不自动授权本工程执行 Shell、写目标仓库或扩大安全声明；如需改变边界，先修改对应契约并固定测试场景。

## Deferred items

以下只是已知边界，不是排期或待办清单；仅在学习者主动选择，或新切片明确依赖时重新评估。

| 项目 | 保留边界 | 重新评估条件 |
| --- | --- | --- |
| Provider 精确计量与摘要质量 | 已有规范请求字节准入和真实 DeepSeek 摘要；尚无 Provider token 校准、输出预留与摘要质量判断 | 真实长上下文运行暴露阈值偏差，或学习者主动选择摘要质量专题 |
| Provider 扩展、活性与重试 | 当前仅 DeepSeek；期限明确但未按代表性延迟样本校准，无自动重试 | 主动接入新 Provider 或开展取消、活性、重试专题 |
| 真正并行工具 | 当前只接受并行上限 1 | 明确选择并行实践，先固定取消与结果配对语义 |
| TUI 历史浏览与高级交互 | 当前只恢复模型 History，不展示旧对话正文 | 新实践被交互缺口实际阻塞，或主动选择该主题 |
| 扩大真实仓库评测 | 当前证据不声称完整覆盖旧 M4.1–M4.3 标准场景 | 新能力需要对应规模的回归，或学习者主动恢复评测 |
