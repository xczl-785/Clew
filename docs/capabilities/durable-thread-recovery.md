# durable-thread-recovery

## Quick Read

- **id**: `durable-thread-recovery`
- **name**: 持久 Thread 与崩溃恢复
- **summary**: 将 Turn 以 JSONL 事实追加到 Thread，并在独占写权下修复中断尾部、写入显式 checkpoint、为新 Session 重建 History 和 Repository Binding。
- **scope**: 包含 Thread 创建、成功/失败 Turn 提交、崩溃尾部修复、显式 compaction checkpoint、顺序与 schema 校验、独占写入、仓库复验和新 Session 投影；不包含自动重试或自动摘要生成。
- **entry_points**:
  - `JsonlThreadStore::create`
  - `JsonlThreadStore::open`
  - `JsonlThreadStore::inspect`
  - `JsonlThreadStore::recovery_events`
  - `JsonlThreadStore::compact`
  - `Agent::with_thread_store`
- **shared_with**:
  - `agent-runtime`
  - `bounded-repository-access`
  - `cli-views`
- **check_on_change**:
  - User、Call、Output 和成功终态必须在相应副作用之前耐久写入。
  - 恢复只重建事实投影，不复活旧 Session 或运行对象。
  - 仓库失效、身份错位、schema/顺序/引用损坏必须在 Model 或工具运行前失败。
  - Thread 状态文件不得位于绑定仓库内。
  - 恢复修复必须幂等，OutcomeUnknown 不得触发工具重执行。
  - 同一时刻只有一个 store 可以取得 Thread 写权。
- **last_verified**: 2026-09-04

## Capability Summary

JSONL 日志是跨进程恢复的事实来源，`InMemoryHistory` 是新 Session 的运行态投影。
每条记录具有 Thread 范围单调序号，并携带产生事实的 Session/Turn/Step 作用域。
Agent 决定写入时机；store 负责追加、同步、校验、崩溃修复和 History 投影。
恢复重新建立 Repository Binding，不恢复旧 Session、模型连接、文件句柄或工具执行现场。Thread 状态文件必须位于绑定仓库之外，避免持久化机制反向修改只读目标。
显式 checkpoint 保留此前全量事实，只改变新 Session 的模型可见 History 投影；摘要由调用者提供，store 不自动生成。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `JsonlThreadStore::create` | 为已绑定仓库创建新 Thread | `src/thread_store.rs` — `JsonlThreadStore::create` | 使用 schema v1 和 `create_new` |
| `JsonlThreadStore::open` | 退出后恢复已有 Thread | `src/thread_store.rs` — `JsonlThreadStore::open` | 校验日志并重建 History 投影 |
| `JsonlThreadStore::inspect` | 不改变 Thread 地查看恢复投影 | `src/thread_store.rs` — `JsonlThreadStore::inspect` | 不取写锁、不截断、不追加修复事实 |
| `JsonlThreadStore::recovery_events` | 查看本次 open 实际执行的修复动作 | `src/thread_store.rs` — `JsonlThreadStore::recovery_events` | 运行态报告，不是持久事实源或恢复输入 |
| `JsonlThreadStore::compact` | 调用者显式提交已接受的完整摘要 | `src/thread_store.rs` — `JsonlThreadStore::compact` | 追加 checkpoint，不删除旧记录 |
| `Agent::with_thread_store` | 新 Session 接管持久事实继续运行 | `src/agent/mod.rs` — `Agent::with_thread_store` | 校验 ThreadId 与工具仓库绑定 |

## Current Rules

### DTR-001: Durable facts and runtime History are separate

Thread 日志持久化领域事实、全局记录顺序及来源作用域；新 Session 从已提交事实重建自己的 `InMemoryHistory`。日志不序列化 `ModelRequest`、TraceRecord、Session 对象或运行资源。

**Evidence**:
- implementation: `src/thread_store.rs` — `ThreadRecord`, `ThreadEvent`, `restore_history`
- test: `tests/m3_1_thread_recovery.rs` — `completed_thread_facts_are_rebuilt_for_a_fresh_session`
- test: `tests/m3_1_thread_recovery.rs` — `session_scoped_call_ids_can_repeat_without_cross_pairing`

### DTR-002: Persistence precedes externally meaningful progress

TurnStarted 与 UserMessage 在请求 Model 前写入；FunctionCallBatch 在执行工具前写入；FunctionCallOutput 在下一次 Model 请求前写入；AssistantMessage 与 TurnCompleted 在成功返回前依次写入。每条 JSONL 追加都会 flush 并同步数据。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`, `persist_event`; `src/thread_store.rs` — `JsonlThreadStore::append_scoped`
- test: `tests/m3_1_thread_recovery.rs` — `durable_facts_precede_model_tool_and_success_boundaries`

### DTR-003: Completed, failed, and interrupted Turns have distinct projections

`TurnCompleted` 与 `TurnFailed` 都提交该 Turn 之前已持久化的 History 事实。没有终态的旧 Turn 会追加 `Interrupted`；其中真实 User、Call 和 Output 继续进入 History，未提交 AssistantMessage 只保留在审计日志中。恢复不会把受控失败误判为中断。

**Evidence**:
- implementation: `src/thread_store.rs` — `restore_history`
- tests: `tests/m3_1_thread_recovery.rs` — `completed_thread_facts_are_rebuilt_for_a_fresh_session`, `a_failed_turn_is_terminal_and_recoverable`
- tests: `tests/m3_2_crash_recovery.rs` — `persisted_output_survives_interruption_without_tool_reexecution`, `uncommitted_assistant_message_remains_auditable_but_is_not_projected`

### DTR-004: Recovery revalidates identity and repository binding

恢复重新规范化日志保存的仓库根。路径不存在、规范化目标改变、ThreadId 不一致，ToolExecutor 已绑定其他仓库，或状态文件位于目标仓库内时，装配在 Model 与工具运行前失败；不会搜索、静默改绑或向目标仓库写入状态。

**Evidence**:
- implementation: `src/thread_store.rs` — `JsonlThreadStore::open`; `src/agent/mod.rs` — `Agent::with_thread_store`; `src/tools/mod.rs` — `ToolExecutor::repository_binding`
- tests: `tests/m3_1_thread_recovery.rs` — `recovery_revalidates_the_persisted_repository_binding`, `attaching_a_store_rejects_a_different_tool_repository`, `creating_a_thread_rejects_an_empty_identity`, `thread_state_cannot_be_created_inside_the_bound_repository`, `opening_forged_state_inside_repository_does_not_create_a_lock_file`

### DTR-005: Torn final records and durable corruption are distinguished

没有换行终止的最后一段字节不构成持久事实，恢复在独占写权下将其修剪。已形成完整行的坏记录、未知 schema、顺序断裂、身份混杂、孤立事件或非法引用稳定失败，不从损坏位置继续恢复。

**Evidence**:
- implementation: `src/thread_store.rs` — `parse_records`, `restore_history`, `ensure_active_scope`, `replay_turn`
- tests: `tests/m3_1_thread_recovery.rs` — `invalid_sequence_fails_closed`; `tests/m3_2_crash_recovery.rs` — `an_unterminated_final_json_fragment_is_discarded_before_recovery_appends`, `a_complete_but_invalid_final_line_is_not_treated_as_a_torn_write`

### DTR-006: Unknown call outcomes are repaired once and never retried

旧 Turn 只有 Call、没有 Output 时，恢复按原 Call 引用追加一次 `CallOutcomeUnknown`，再追加 `Interrupted`。History 为该 Call 生成明确的错误 Output，说明结果未知且不能作为仓库证据；恢复不执行工具。若恢复自身在两个修复事实之间中断，下次只补缺少的记录。

**Evidence**:
- implementation: `src/thread_store.rs` — `find_incomplete_turn`, `unresolved_call_ids`, `extend_with_repair_records`
- tests: `tests/m3_2_crash_recovery.rs` — `dangling_call_is_repaired_once_and_projected_as_unknown_output`, `recovery_continues_after_only_outcome_unknown_was_persisted`

### DTR-007: Thread write ownership follows an OS lock lifetime

创建或恢复 store 时必须先取得相邻 sidecar 文件的 OS 独占锁；锁被其他句柄或进程持有时返回 `ThreadAlreadyActive`。锁随 store 文件句柄关闭或进程退出自动释放，sidecar 文件是否留存不表示 Session 仍活跃。JSONL 本体不被锁住，仍可作为只读审计输入。

**Evidence**:
- implementation: `src/thread_store.rs` — `acquire_thread_lock`, `JsonlThreadStore::_lock`
- test: `tests/m3_2_crash_recovery.rs` — `a_second_writer_is_rejected_until_the_first_store_is_dropped`

### DTR-008: Inspection is a read-only projection

`JsonlThreadStore::inspect` 可以在 writer 活跃时读取完整事实，并通过 `recovery_required` 表示当前快照是否需要恢复。它可以计算恢复后的 History 条目数，但不取得写锁、不修剪末尾、不追加 `Interrupted` 或其他事实；只有 `open` 执行恢复。

**Evidence**:
- implementation: `src/thread_store.rs` — `JsonlThreadStore::inspect`, `ThreadInspection`
- test: `tests/m3_2_crash_recovery.rs` — `read_only_inspection_neither_locks_nor_repairs_the_thread`

### DTR-009: Recovery reports only actions it actually performed

`JsonlThreadStore::open` 在成功返回的 store 上保留本次实际完成的低敏感恢复事件：修剪多少末尾字节、为哪个旧 Call 记录 OutcomeUnknown、为哪个旧 Turn 记录 Interrupted。已完整恢复的 Thread 返回空列表；报告不持久化、不回流给 Model，Interface 不通过前后日志猜测恢复动作。

**Evidence**:
- implementation: `src/thread_store.rs` — `ThreadRecoveryEvent`, `JsonlThreadStore::open`, `JsonlThreadStore::recovery_events`
- tests: `tests/m3_2_crash_recovery.rs` — `dangling_call_is_repaired_once_and_projected_as_unknown_output`, `an_unterminated_final_json_fragment_is_discarded_before_recovery_appends`

### DTR-010: Compaction changes projection without deleting facts

checkpoint 只能在无活跃 Turn 时以 Thread scope 追加，摘要不得为空，`compacted_through_sequence` 必须恰好指向 checkpoint 的前一条记录。恢复先校验完整前缀，再用最近 checkpoint 的 `CompactionSummary` 加后续事实重建 History；此前 User、Assistant、Call 和 Output 仍留在 JSONL 中可审计。

**Evidence**:
- implementation: `src/thread_store.rs` — `JsonlThreadStore::compact`, `ensure_valid_checkpoint`, `restore_history`
- tests: `tests/m3_3_context_compaction.rs` — `checkpoint_replaces_prior_model_history_without_deleting_durable_facts`, `empty_compaction_summary_is_rejected_without_appending_a_record`, `forged_checkpoint_boundary_is_rejected_instead_of_hiding_unvalidated_facts`

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| Agent 顺序 | 写入失败关闭 Turn，Call 先于工具，Output 先于后续 Model | `src/agent/mod.rs` — `Agent::run_turn`; `durable_facts_precede_model_tool_and_success_boundaries` |
| History 投影 | 完整 Turn 的消息和 Call/Output 顺序保持一致 | `completed_thread_facts_are_rebuilt_for_a_fresh_session` |
| Repository Binding | 恢复路径与工具绑定不能失效或错位 | `recovery_revalidates_the_persisted_repository_binding`, `attaching_a_store_rejects_a_different_tool_repository` |
| 只读目标 | Thread 状态不能写入绑定仓库 | `thread_state_cannot_be_created_inside_the_bound_repository` |
| CLI lifecycle | create/show/resume 建立正确 Thread/Session 边界 | `tests/cli_views.rs` — `thread_create_show_and_resume_use_the_persisted_binding` |
| 日志兼容 | schema、序号、身份和引用继续严格校验 | `src/thread_store.rs` — `parse_records`, `restore_history` |
| 崩溃修复 | Interrupted/OutcomeUnknown 只追加一次，真实 Output 保留，未提交 Assistant 不投影 | `tests/m3_2_crash_recovery.rs` |
| 并发恢复 | 第二个 writer 在 Model/工具运行前被拒绝，释放后可恢复 | `a_second_writer_is_rejected_until_the_first_store_is_dropped` |
| 只读查看 | show/inspect 不持锁也不写入恢复事实 | `read_only_inspection_neither_locks_nor_repairs_the_thread` |
| 恢复可观察性 | 报告来自本次实际修复，不复制内容或驱动恢复 | `JsonlThreadStore::recovery_events`, `trace_projects_recovery_events_before_the_run_status` |
| checkpoint | 旧日志保留，最近有效摘要替代此前模型投影，伪造边界失败关闭 | `tests/m3_3_context_compaction.rs` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| Turn 与副作用顺序 | Agent 决定事实提交点，store 不反向驱动循环 | yes，`agent-runtime` |
| Repository Binding | store 只调用统一绑定能力，不复制路径安全规则 | yes，`bounded-repository-access` |
| CLI 生命周期 | CLI 创建新 Session 并装配 store，不自行解释日志 | yes，`cli-views` |

## Uncertainties

- 无。自动摘要生成明确不属于当前能力。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| Agent runtime | 在控制面边界提交持久事实并取得恢复 History | `src/agent/mod.rs` — `Agent::with_thread_store`, `persist_event` |
| CLI composition root | 创建、查看和恢复 JSONL Thread | `src/main.rs` — `run`, `run_thread_command` |
| M3.2 recovery walkthrough | 逐节点展示崩溃尾部、恢复追加和新 Session History 投影 | `examples/m3_2_recovery_walkthrough.rs` |
| M3.3 context walkthrough | 逐节点展示超限终态、checkpoint 追加、旧日志保留和新投影 | `examples/m3_3_context_compaction_walkthrough.rs` |
| M3.1 integration tests | 验证正常/失败恢复、写入顺序、身份与仓库边界 | `tests/m3_1_thread_recovery.rs` |
| M3.2 integration tests | 验证中断投影、OutcomeUnknown、残缺末行、幂等修复和独占写入 | `tests/m3_2_crash_recovery.rs` |

## Archive Pointer

- M3 当前切片与后续恢复修复门禁见 `docs/STATUS.md`。
