# durable-thread-recovery

## Quick Read

- **id**: `durable-thread-recovery`
- **name**: 持久 Thread 与正常恢复
- **summary**: 将完整 Turn 以 JSONL 事实追加到 Thread，并在进程退出后为新 Session 重建 History 和 Repository Binding。
- **scope**: 包含 Thread 创建、完整成功/失败 Turn 的提交、顺序与 schema 校验、仓库复验和新 Session 投影；不包含崩溃尾部修复、独占写锁、自动重试、容量判断或 compaction。
- **entry_points**:
  - `JsonlThreadStore::create`
  - `JsonlThreadStore::open`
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
- **last_verified**: 2026-09-03

## Capability Summary

JSONL 日志是跨进程恢复的事实来源，`InMemoryHistory` 是新 Session 的运行态投影。
每条记录具有 Thread 范围单调序号，并携带产生事实的 Session/Turn/Step 作用域。
Agent 决定写入时机；store 负责追加、同步、校验和完整 Turn 的投影。
恢复重新建立 Repository Binding，不恢复旧 Session、模型连接、文件句柄或工具执行现场。Thread 状态文件必须位于绑定仓库之外，避免持久化机制反向修改只读目标。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `JsonlThreadStore::create` | 为已绑定仓库创建新 Thread | `src/thread_store.rs` — `JsonlThreadStore::create` | 使用 schema v1 和 `create_new` |
| `JsonlThreadStore::open` | 退出后恢复已有 Thread | `src/thread_store.rs` — `JsonlThreadStore::open` | 校验日志并重建 History 投影 |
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

### DTR-003: Completed and failed Turns are recoverable terminals

`TurnCompleted` 与 `TurnFailed` 都提交该 Turn 之前已持久化的 History 事实。恢复不会把受控失败误判为中断；没有终态的 Turn 在 M3.1 明确返回 `IncompleteTurn`，不猜测或跳过。

**Evidence**:
- implementation: `src/thread_store.rs` — `restore_history`
- tests: `tests/m3_1_thread_recovery.rs` — `completed_thread_facts_are_rebuilt_for_a_fresh_session`, `a_failed_turn_is_terminal_and_recoverable`

### DTR-004: Recovery revalidates identity and repository binding

恢复重新规范化日志保存的仓库根。路径不存在、规范化目标改变、ThreadId 不一致，ToolExecutor 已绑定其他仓库，或状态文件位于目标仓库内时，装配在 Model 与工具运行前失败；不会搜索、静默改绑或向目标仓库写入状态。

**Evidence**:
- implementation: `src/thread_store.rs` — `JsonlThreadStore::open`; `src/agent/mod.rs` — `Agent::with_thread_store`; `src/tools/mod.rs` — `ToolExecutor::repository_binding`
- tests: `tests/m3_1_thread_recovery.rs` — `recovery_revalidates_the_persisted_repository_binding`, `attaching_a_store_rejects_a_different_tool_repository`, `creating_a_thread_rejects_an_empty_identity`, `thread_state_cannot_be_created_inside_the_bound_repository`

### DTR-005: Normal recovery fails closed on invalid logs

M3.1 要求 schema 版本、Thread 范围序号、生命周期作用域和 Call/Output 引用合法。未知 schema、顺序断裂、身份混杂、孤立事件或不完整 Turn 返回稳定 store 错误，不从损坏位置继续恢复。

**Evidence**:
- implementation: `src/thread_store.rs` — `parse_records`, `restore_history`, `ensure_active_scope`, `replay_turn`
- test: `tests/m3_1_thread_recovery.rs` — 所有命名测试；`src/history/mod.rs` — `InMemoryHistory` 单元测试

## Impact Surface

| Area | What to check | Evidence |
| --- | --- | --- |
| Agent 顺序 | 写入失败关闭 Turn，Call 先于工具，Output 先于后续 Model | `src/agent/mod.rs` — `Agent::run_turn`; `durable_facts_precede_model_tool_and_success_boundaries` |
| History 投影 | 完整 Turn 的消息和 Call/Output 顺序保持一致 | `completed_thread_facts_are_rebuilt_for_a_fresh_session` |
| Repository Binding | 恢复路径与工具绑定不能失效或错位 | `recovery_revalidates_the_persisted_repository_binding`, `attaching_a_store_rejects_a_different_tool_repository` |
| 只读目标 | Thread 状态不能写入绑定仓库 | `thread_state_cannot_be_created_inside_the_bound_repository` |
| CLI lifecycle | create/show/resume 建立正确 Thread/Session 边界 | `tests/cli_views.rs` — `thread_create_show_and_resume_use_the_persisted_binding` |
| 日志兼容 | schema、序号、身份和引用继续严格校验 | `src/thread_store.rs` — `parse_records`, `restore_history` |

## Shared Rules Dependency

| Shared rule | Dependency | Shared owner confirmed |
| --- | --- | --- |
| Turn 与副作用顺序 | Agent 决定事实提交点，store 不反向驱动循环 | yes，`agent-runtime` |
| Repository Binding | store 只调用统一绑定能力，不复制路径安全规则 | yes，`bounded-repository-access` |
| CLI 生命周期 | CLI 创建新 Session 并装配 store，不自行解释日志 | yes，`cli-views` |

## Uncertainties

- 无。崩溃尾部、并发写入和容量策略是明确未实现的后续范围，不是当前能力的不确定事实。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| Agent runtime | 在控制面边界提交持久事实并取得恢复 History | `src/agent/mod.rs` — `Agent::with_thread_store`, `persist_event` |
| CLI composition root | 创建、查看和恢复 JSONL Thread | `src/main.rs` — `run`, `run_thread_command` |
| M3.1 integration tests | 验证正常/失败恢复、写入顺序、身份与仓库边界 | `tests/m3_1_thread_recovery.rs` |

## Archive Pointer

- M3 当前切片与后续恢复修复门禁见 `docs/STATUS.md`。
