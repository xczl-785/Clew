# 实践 0004 无界面验收与收束

本记录封存 2026-09-28 的验证结果，当前动作只看 [STATUS](../STATUS.md)。本轮未改运行时代码；学习者此前已复核 A/B/C 控制语义，本轮明确将 TUI 手动测试留给自己，Agent 负责无界面验证和文档收尾。这里的关闭结论不代表本轮 TUI 手动验收已经通过。

## 来源与范围

上游 Codex 仓库 `docs/learning/practice/0004-cancellation-propagation-lab.md` 和 `materials/0004-cancellation-acceptance.md` 要求取消传播与部分完成状态，保持串行工具批次。上游没有 A–E 切片，也没有要求通用模型、压缩或工具重试。

本地提交 `1dede2b` 引入 A–E 分组：A 主要承接原始实验，B/C 是实践区重试扩展，D 是缺乏当前实际故障依据的候选，E 是与 0003/0004 恢复验收重叠的本地分组。文档与提交不足以确定最初提议者，不归因给学习者或 Agent。B/C 已获确认并实现，此次来源纠正不撤销实现。

D 保持带启动条件的延期，不阻塞关闭；E 并入阶段验收，不再作为独立开发项。上游正式下一实验是 `0005-bounded-parallel-tool-scheduling-lab.md`，用户明确留到下一对话。本轮未修改外部学习仓库，其旧 prepared 状态不覆盖本地进度。完整来源映射见 [实践计划](../PRACTICE_PLAN.md)。

## 原始验收证据

下表测试除注明外均位于 `tests/turn_cancellation.rs`。测试证据按行为组合映射，不要求一项一个测试文件。

| 原始项 | 证据与观察 |
| --- | --- |
| C1 模型等待取消 | `cancellation_stops_a_pending_model_request_without_a_model_failure`；本轮改为 Notify 确认请求已进入等待，避免依赖一次 yield 推测阶段 |
| C2 工具开始前取消 | 新增 `cancellation_after_batch_commit_skips_every_tool_before_start`；批次提交后取消，零工具执行，所有 Call 收口为跳过 |
| C3 工具运行中取消 | `cancellation_does_not_wait_for_a_running_tool_or_accept_its_late_result`；channel 确认工具开始后取消，未释放工具仍可结束 Turn |
| C4 已完成结果保护 | 新增 `committed_success_or_failure_survives_repeated_cancellation_and_observer_failure`；OutputRecorded 提交事件后请求取消，真实内容及成功／失败类别保持 |
| C5 迟到结果隔离 | `cancellation_does_not_wait_for_a_running_tool_or_accept_its_late_result`；取消后释放工作线程，原输出保持未确认，批次只有两条 Output；遗留任务容量另由 `orphaned_workers_use_finite_capacity_and_a_new_call_fails_explicitly` 验证 |
| C6 部分批次保留 | 新增提交边界测试；第一项真实结果保留，第二项未执行且明确跳过，无下一次模型请求 |
| C7 失败后取消 | 新增提交边界测试的失败分支；真实错误不改写成取消或未执行 |
| C8 持久化与重启 | `cancelled_batch_recovers_without_replaying_or_marking_calls_unknown` 与新增提交边界测试；恢复无需追加修复事件，取消终态及配对结果保留 |
| C9 重复取消 | 新增提交边界测试连续发出取消，持久日志严格只有两条 Output 和一个取消终态，无完成终态 |

新增提交边界测试同时模拟观察者投递失败，证明它不拥有运行时终态。原先工具内部先取消后返回结果的测试仍用于合法竞争下的收口检查，不再用它单独证明“成功结果已提交”。同步依赖提交事件、Notify 或 channel，不用睡眠猜竞争顺序。

## 本地扩展及 E 的证据

- B：`tests/model_retry.rs`，10 项，覆盖分类、同一请求、总期限、退避及后续尝试取消。
- C：`tests/m3_4_auto_compaction.rs`，13 项；`src/agent/mod.rs::checkpoint_write_failure_never_resamples_and_requires_recovery` 覆盖持久化失败后停止原 Session。候选返回后不重发、提交前后取消和恢复边界延续已确认契约。
- E：`a_cancelled_turn_does_not_prevent_the_same_session_from_accepting_a_new_turn`；`tests/m3_2_crash_recovery.rs` 的 `dangling_call_is_repaired_once_and_projected_as_unknown_output`、`persisted_output_survives_interruption_without_tool_reexecution`。恢复保留旧事实，新问题进入新 Turn，不重放旧工具。
- 持久化失败优先级：`src/agent/mod.rs::cancellation_terminal_write_failure_stops_the_session_and_recovers_as_interrupted`。

## 验证结果与限制

- 取消专项 9 项通过，包括新增 2 项和加强的模型等待同步。
- `cargo test --offline -- --skip allows_internal_symlinks_and_rejects_external_symlinks` 完整回归通过；唯一显式跳过项为既知 Windows 符号链接权限用例，不能宣称该项通过。
- `cargo fmt --check`、`git diff --check` 通过。
- 未调用真实 Provider，未启动交互界面。完整测试包含无需界面的 TUI 单元测试；本轮人工 TUI 操作与结果由学习者负责。
- 摘要语义纠错、部分 write/flush/sync 故障注入和通用工具重试没有新增要求；已知候选按 STATUS 的启动条件管理，不隐式变成 0005 前置。

本轮完成 Agent 负责的 0004 收尾。后续手动反馈若发现问题再修正；005 需下一对话明确启动。
