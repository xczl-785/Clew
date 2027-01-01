# durable-thread-recovery

## Quick Read

- **id**: `durable-thread-recovery`
- **name**: 持久 Thread 与崩溃恢复
- **summary**: 将 Turn 以 JSONL 事实追加到 Thread，并在独占写权下修复中断尾部、写入显式或活跃 Turn 内自动 checkpoint、为新 Session 重建 History 和 Repository Binding。
- **scope**: 包含 Thread 创建、成功/失败/取消 Turn 提交、崩溃尾部修复、显式及活跃 Turn 内自动 compaction checkpoint、兼容读取、顺序锚点与身份校验、独占写入、仓库复验和新 Session 投影；只对幂等文件操作作有限短退避；自动摘要候选生成由 Agent 与 Compactor 负责，本能力只持久化调用者已接受的完整摘要。
- **entry_points**:
  - `JsonlThreadStore::create`
  - `JsonlThreadStore::open`
  - `JsonlThreadStore::inspect`
  - `JsonlThreadStore::inspect_header`、`read_display_snapshot`、`ThreadReadHandle::snapshot`
  - `JsonlThreadStore::recovery_events`
  - `JsonlThreadStore::compact`
  - `Agent::with_thread_store`
- **shared_with**:
  - `agent-runtime`
  - `bounded-repository-access`
  - `cli-views`
  - [subagents](subagents.md)：子Thread来源、协作消息与显式恢复复用本能力；关系目录和永久关闭元数据归协作层。
- **check_on_change**:
  - `DTR-002`：User、Call、Output 或成功终态的持久化顺序变化。
  - `DTR-001`、`DTR-003`、`DTR-006`、`DTR-010`：事实日志、恢复投影、修复或 checkpoint 变化。
  - `DTR-004`、`DTR-005`：仓库、身份、schema、顺序或引用校验变化。
  - `DTR-007`、`DTR-008`、`DTR-009`：写权、只读查看或恢复报告变化。
  - `DTR-011`、`DTR-012`：取消终态、逐消息提交及旧事件兼容变化。
  - 子来源schema、协作消息、inspect/open或写权变化时，同步复核[subagents验证入口](subagents.md#验证入口与影响面)，尤其只读发现与显式恢复的分界。
- **verification**: 2026-10-22 write/flush/sync故障注入及失败writer修正已验证，默认并行完整回归729通过；范围与限制见故障注入交付。此前逐消息提交证据见 DTR-012，历史全库范围见 M0.5 交付记录。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `turn_started.task_kind` | 保存和恢复Regular/Compact任务分类 | `src/thread_store.rs` — `task_kind_tests`；`src/thread_store/projection.rs` — `project_display_history` | 旧缺省及未知类型处理归[任务类型契约](../docs/contracts/PERSISTENCE_CONTRACT.md#任务类型)，不把checkpoint等同于独立压缩任务 |
| `JsonlThreadStore::create` | 为已绑定仓库创建新 Thread | `src/thread_store.rs` — `JsonlThreadStore::create` | 使用 schema v1 和 `create_new` |
| `JsonlThreadStore::open` | 退出后恢复已有 Thread | `src/thread_store.rs` — `JsonlThreadStore::open` | 校验日志并重建 History 投影 |
| `JsonlThreadStore::inspect` | 不改变 Thread 地查看恢复投影 | `src/thread_store.rs` — `JsonlThreadStore::inspect` | 不取写锁、不截断、不追加修复事实 |
| `ThreadReadHandle::snapshot`、`JsonlThreadStore::read_display_snapshot` | 活跃写方提交水位或离线完整行的只读展示 | `src/thread_store/read.rs` — `ThreadReadHandle`、`ThreadDisplaySnapshot` | 不使用虚拟修复展示；唯一规则见[只读展示契约](../docs/contracts/PERSISTENCE_CONTRACT.md#只读展示快照) |
| `JsonlThreadStore::recovery_events` | 查看本次 open 实际执行的修复动作 | `src/thread_store.rs` — `JsonlThreadStore::recovery_events` | 运行态报告，不是持久事实源或恢复输入 |
| `JsonlThreadStore::compact` | 调用者提交已接受的完整摘要 | `src/thread_store.rs` — `JsonlThreadStore::compact` | 可用于 Turn 外显式或活跃 Turn 内自动 checkpoint；不删除旧记录 |
| `Agent::with_thread_store` | 新 Session 接管持久事实继续运行 | `src/agent/mod.rs` — `Agent::with_thread_store` | 校验 ThreadId 与工具仓库绑定 |

## Current Rules

### DTR-001: Durable facts and runtime History are separate

Thread 日志持久化领域事实、全局记录顺序及来源作用域；新 Session 从已提交事实重建自己的 `InMemoryHistory`。日志不序列化 `ModelRequest`、TraceRecord、Session 对象或运行资源。

普通请求实际报告的用量（含重试尝试与非自然终态）另以`ModelUsageRecorded`元数据保存在同一Thread日志，恢复累计与最近实际模型，不进入模型History或重放Trace；压缩checkpoint不裁剪累计，旧头缺少计量声明时明确历史不完整。完整提交、身份校验及失败语义归[用量持久化契约](../docs/contracts/PERSISTENCE_CONTRACT.md#请求用量持久化)，展示口径见[模型服务MS-019](model-services.md#ms-019-模型用量与缓存命中观测)。

**Evidence**:
- implementation: `src/thread_store.rs` — `ThreadRecord`, `ThreadEvent`; `src/thread_store/projection.rs` — `restore_history`
- implementation: `src/usage.rs` — `UsageSample`, `UsageSnapshot`; `src/thread_store.rs` — `RestoredSessionView.usage`
- tests: `src/thread_store/usage_tests.rs` — `usage_survives_two_reopens_and_compaction_then_extends_in_a_new_session`, `old_header_is_incomplete_and_truncated_tail_does_not_invent_usage`, `failed_sync_does_not_publish_usage_but_recovery_reads_the_actual_record`
- test: `tests/m3_1_thread_recovery.rs` — `completed_thread_facts_are_rebuilt_for_a_fresh_session`
- test: `tests/m3_1_thread_recovery.rs` — `session_scoped_call_ids_can_repeat_without_cross_pairing`

### DTR-002: Persistence precedes externally meaningful progress

TurnStarted 与用户输入在对应 Model 请求前写入；FunctionCallBatch 和 FunctionCallOutput 先持久化、再应用到运行态 History。可 Steer 入口使用带身份的 `UserMessageSubmitted` 与独立 `AssistantMessageCommitted`，完整助手消息可先提交而 Turn 继续；旧入口保留 `UserMessage`/`AssistantMessage` 与终态解释。核心事实及实报用量追加仍先 flush、sync，再公布水位。CommandActivity 展示记录只 flush；失败时在同一写锁下回滚该次尾部，回滚成功不阻断会话。核心写入不确定时结束当前轮，可持原写锁重新读取并恢复后开始下一轮，不能盲重试整条追加或沿用可能与持久事实分歧的运行态。逐消息事实与旧事件兼容边界以[持久契约](../docs/contracts/PERSISTENCE_CONTRACT.md)为准。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`, `persist_event`; `src/thread_store.rs` — `JsonlThreadStore::append_scoped`
- tests: `tests/m3_1_thread_recovery.rs` — `durable_facts_precede_model_tool_and_success_boundaries`; `src/agent/mod.rs` — `failed_call_batch_persistence_does_not_advance_runtime_history`, `failed_output_persistence_does_not_advance_runtime_history`
- tests: `src/agent/mod.rs` — `parallel_output_write_failure_preserves_only_the_durable_prefix`（并行结果按序提交中途失败，仅保留已落盘前缀，Session fail-stop）
- tests: `src/thread_store/fault_injection.rs` — 部分写入失败后销毁不补写、序列化中的I/O错误分类、失效writer拒绝后续追加。
- tests: `src/agent/tests/persistence_faults.rs` — write/flush/sync故障覆盖Turn开始、用户/助手消息、终态、Call/Output及checkpoint；验证回执、History、副作用、fail-stop、完整或残缺记录恢复、重复恢复幂等及新Session继续。

### DTR-003: Completed, failed, and interrupted Turns have distinct projections

终态区分成功、受控失败、取消和中断：没有终态的旧 Turn 恢复时追加 `Interrupted`，受控失败不误判为中断。此前持久化的 User、Call 和 Output 继续投影；助手消息按事件种类解释：旧 `AssistantMessage` 是待终态确认的候选，缺少提交条件时只留审计记录；新 `AssistantMessageCommitted` 自身已经完成提交，后续取消、失败或中断不撤回。不能从缺少 `TurnCompleted` 推断所有助手消息均未交付。逐消息证据见 DTR-012，规范归[持久契约](../docs/contracts/PERSISTENCE_CONTRACT.md)。

成功 `TurnCompleted` 的可选 `elapsed_ms` 作为终态元数据恢复，缺失与零值分开处理，旧记录不补造耗时，也不改变模型正文和 History。证据：`tests/turn_elapsed.rs::successful_turn_persists_elapsed_metadata_without_changing_answer`；界面归属见 [tui-conversation](tui-conversation.md) 的 CV-009。

**Evidence**:
- implementation: `src/thread_store/projection.rs` — `restore_history`
- tests: `tests/m3_1_thread_recovery.rs` — `completed_thread_facts_are_rebuilt_for_a_fresh_session`, `a_failed_turn_is_terminal_and_recoverable`
- tests: `tests/m3_2_crash_recovery.rs` — `persisted_output_survives_interruption_without_tool_reexecution`, `uncommitted_assistant_message_remains_auditable_but_is_not_projected`
- tests: `tests/parallel_tool_scheduling.rs` — `parallel_cancellation_persists_real_results_and_recovers_without_replay`（并行部分完成后取消的真实结果与合成结果有序恢复）

### DTR-004: Recovery revalidates identity and repository binding

恢复重新规范化日志保存的仓库根。路径不存在、规范化目标改变、ThreadId 不一致，ToolExecutor 已绑定其他仓库，或状态文件位于目标仓库内时，装配在 Model 与工具运行前失败；不会搜索、静默改绑或向目标仓库写入状态。

**Evidence**:
- implementation: `src/thread_store.rs` — `JsonlThreadStore::open`; `src/agent/mod.rs` — `Agent::with_thread_store`; `src/tools/mod.rs` — `ToolExecutor::repository_binding`
- tests: `tests/m3_1_thread_recovery.rs` — `recovery_revalidates_the_persisted_repository_binding`, `attaching_a_store_rejects_a_different_tool_repository`, `creating_a_thread_rejects_an_empty_identity`, `thread_state_cannot_be_created_inside_the_bound_repository`, `opening_forged_state_inside_repository_does_not_create_a_lock_file`

### DTR-005: Torn final records and durable corruption are distinguished

JSONL 逐行流式读取，不设单会话 64 MiB 上限。兼容 UTF-8 BOM、空行、附加字段和未知事件；序号缺口保留原锚点并告警，不重编号。损坏的尾行（包括已有换行）仅在独占写权下修剪；中间坏行保留原字节、跳过并提示。Thread 身份混杂和无有效头仍拒绝。只读展示不依赖整段模型回放成功；有明确解析损坏时，执行恢复保留最新可验证 checkpoint 切点及摘要、可复验的保留输入与成对工具事实；旧压缩内容不会复活。无法复验的工具窗口降为摘要，恢复后的正常会话仍可再次压缩并冷重开。未确认结果以未知错误占位，不重放工具，不从损坏元数据还原权限或原生供应商状态。

**Evidence**:
- implementation: `src/thread_store.rs` — `parse_records`; `src/thread_store/projection.rs` — `restore_history`, `ensure_active_scope`, `replay_turn`
- tests: `src/thread_store/compatibility_tests.rs` — 序号缺口、损坏中间行、冷读无锁及写失败恢复； `tests/m3_2_crash_recovery.rs` — `an_unterminated_final_json_fragment_is_discarded_before_recovery_appends`, `a_complete_but_invalid_final_line_is_not_treated_as_a_torn_write`

### DTR-006: Unknown call outcomes are repaired once and never retried

旧 Turn 只有 Call、没有 Output 时，恢复按原 Call 引用追加一次 `CallOutcomeUnknown`，再追加 `Interrupted`。History 为该 Call 生成明确的错误 Output，说明结果未知且不能作为仓库证据；恢复不执行工具。若恢复自身在两个修复事实之间中断，下次只补缺少的记录。

**Evidence**:
- implementation: `src/thread_store.rs` — `find_incomplete_turn`, `unresolved_call_ids`, `extend_with_repair_records`
- tests: `tests/m3_2_crash_recovery.rs` — `dangling_call_is_repaired_once_and_projected_as_unknown_output`, `recovery_continues_after_only_outcome_unknown_was_persisted`
- tests: `tests/parallel_tool_scheduling.rs` — `losing_parallel_agent_memory_recovers_even_completed_b_as_unknown`（已接受但未落盘的并行结果丢失后按未知恢复；任务丢弃模拟内存丢失，不代表实际 OS 强杀测试）

### DTR-007: Thread write ownership follows an OS lock lifetime

创建或恢复 store 时必须先取得相邻 sidecar 文件的 OS 独占锁；锁被其他句柄或进程持有时返回 `ThreadAlreadyActive`。锁随 store 文件句柄关闭或进程退出自动释放，sidecar 文件是否留存不表示 Session 仍活跃。JSONL 本体不被锁住，仍可作为只读审计输入。

**Evidence**:
- implementation: `src/thread_store.rs` — `acquire_thread_lock`, `JsonlThreadStore::_lock`
- test: `tests/m3_2_crash_recovery.rs` — `a_second_writer_is_rejected_until_the_first_store_is_dropped`

### DTR-008: Inspection is a read-only projection

旧日志没有 `.lock` 不阻断只读打开，也不为查看创建锁文件；实际执行/编辑仍取得原独占写锁。`JsonlThreadStore::inspect`以只读方式检查日志，并通过`recovery_required`表示是否需要恢复；它可计算恢复后的History条目数，但不取得写锁、不修剪末尾、不追加事实，只有`open`执行恢复。协作详情使用单独的`ThreadDisplaySnapshot`真实事实投影：活跃写方的水位句柄与离线完整行读取按[只读展示契约](../docs/contracts/PERSISTENCE_CONTRACT.md#只读展示快照)区分，不用inspect计算出的恢复结果冒充已提交事实。

**Evidence**:
- implementation: `src/thread_store.rs` — `JsonlThreadStore::inspect`, `ThreadInspection`
- implementation: `src/thread_store/read.rs` — `ThreadReadHandle::snapshot`, `JsonlThreadStore::read_display_snapshot`, `inspect_header`
- test: `tests/m3_2_crash_recovery.rs` — `read_only_inspection_neither_locks_nor_repairs_the_thread`
- test: `src/thread_store/read_tests.rs` — `failed_write_never_publishes_uncommitted_bytes_to_live_reader`, `pending_call_stays_a_call_without_virtual_unknown_or_interrupted_entries`, `live_read_tracks_checkpoint_and_reopened_store_commits`

### DTR-009: Recovery reports only actions it actually performed

`JsonlThreadStore::open` 在成功返回的 store 上保留本次实际完成的低敏感恢复事件：修剪多少末尾字节、为哪个旧 Call 记录 OutcomeUnknown、为哪个旧 Turn 记录 Interrupted。已完整恢复的 Thread 返回空列表；报告不持久化、不回流给 Model，Interface 不通过前后日志猜测恢复动作。

**Evidence**:
- implementation: `src/thread_store.rs` — `ThreadRecoveryEvent`, `JsonlThreadStore::open`, `JsonlThreadStore::recovery_events`
- tests: `tests/m3_2_crash_recovery.rs` — `dangling_call_is_repaired_once_and_projected_as_unknown_output`, `an_unterminated_final_json_fragment_is_discarded_before_recovery_appends`

### DTR-010: Compaction changes projection without deleting facts

checkpoint 可以在 Turn 外显式追加，也可以在活跃 Turn 的工具 Output 已持久化、下一 Step 尚未采样时自动追加。摘要不得为空，`compacted_through_sequence` 必须恰好指向 checkpoint 的前一条记录。自动路径先持久化 checkpoint、再替换 Agent 运行态 History；恢复先校验完整前缀，再用最近 checkpoint 的 `CompactionSummary` 加后续事实重建 History。此前 User、Assistant、Call 和 Output 仍留在 JSONL 中可审计。

Responses新上下文摘要通过`compact_new_model_context`提交显式`model_context=new_context`；字段缺失的旧checkpoint保持原语义，不能用它覆盖Responses状态。准入和恢复边界由[持久恢复契约](../docs/contracts/PERSISTENCE_CONTRACT.md)拥有；回归见`tests/responses_state.rs::local_summary_explicitly_starts_new_context_and_continues_the_same_turn`及`src/model/siwc/tests.rs`的真实HTTP摘要/失败/取消场景。

**Evidence**:
- implementation: `src/thread_store.rs` — `JsonlThreadStore::compact`; `src/thread_store/projection.rs` — `ensure_valid_checkpoint`, `restore_history`
- tests: `tests/m3_3_context_compaction.rs` — `checkpoint_replaces_prior_model_history_without_deleting_durable_facts`, `empty_compaction_summary_is_rejected_without_appending_a_record`, `forged_checkpoint_boundary_is_rejected_instead_of_hiding_unvalidated_facts`; `tests/m3_4_auto_compaction.rs` — `tool_follow_up_is_compacted_persisted_and_sampled_in_the_same_turn`

### DTR-011: Cancelled Turns remain terminal and recoverable

`TurnCancelled` 独立于失败和中断。其前已提交的 User、Call、真实 Output、执行结果未确认的中止 Output 及未启动跳过 Output 保留并重建；取消终态不会触发 `CallOutcomeUnknown` 或旧 Call 自动重放。迟到工具结果不能改写已提交的中止 Output。终态写入失败则保持现有 Session fail-stop 和中断恢复规则。

**Evidence**:
- implementation: `src/thread_store.rs`, `src/thread_store/projection.rs`
- tests: `tests/turn_cancellation.rs` — `cancelled_batch_recovers_without_replaying_or_marking_calls_unknown`; `src/agent/mod.rs` — `cancellation_terminal_write_failure_stops_the_session_and_recovers_as_interrupted`

### DTR-012: Explicit message commits survive unfinished Turns

新增带输入身份的用户记录与独立 committed 助手消息；新消息完成事实不依赖 TurnCompleted，后续取消、失败或 Interrupted 保留它。旧候选回答不因新事件存在而自动提升为已交付。新实现读取旧日志，旧二进制识别新事件不在保证范围内。

**Evidence**:
- implementation: `src/thread_store.rs` — `ThreadEvent`; `src/thread_store/projection.rs` — `restore_history`, `replay_turn`, `project_display_history`
- tests: `tests/steer_recovery.rs`、`tests/steer_runtime_edges.rs`；原 `tests/m3_1_thread_recovery.rs`、`tests/m3_2_crash_recovery.rs`、`tests/recovery_tool_display.rs` 保持兼容验证。
- 验证范围：2026-10-20，逐消息提交与旧日志恢复；不包含客户端断线恢复或跨重启自动执行。


## Impact Surface

| Change area | Recheck |
| --- | --- |
| Agent 提交顺序与逐消息完成 | `DTR-002`, `DTR-012` |
| 取消终态与恢复 | `DTR-011`, `DTR-003` |
| History 与终态投影 | `DTR-001`, `DTR-003` |
| 用量元数据、恢复累计或历史完整性 | `DTR-001`；model-services `MS-019`；Thread计量身份、旧头、重复恢复与同步失败测试 |
| Repository Binding 与状态文件位置 | `DTR-004`; [`bounded-repository-access`](bounded-repository-access.md): `RR-001`–`RR-003` |
| 日志校验与崩溃修复 | `DTR-005`, `DTR-006` |
| 独占写权与只读查看 | `DTR-007`, `DTR-008` |
| 恢复报告 | `DTR-009` |
| checkpoint 与投影替换 | `DTR-010` |
| CLI lifecycle | [`cli-views`](cli-views.md): `CV-007`, `CV-008` |

## Shared Rules Dependency

| Shared boundary | Canonical rules |
| --- | --- |
| Turn 与副作用顺序 | [`agent-runtime`](agent-runtime.md): `AR-001`, `AR-002`；本能力持久化规则为 `DTR-002` |
| Repository Binding | [`bounded-repository-access`](bounded-repository-access.md): `RR-001`–`RR-003` |
| CLI 生命周期与投影 | [`cli-views`](cli-views.md): `CV-007`, `CV-008`；恢复展示见tui-conversation |

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| Agent runtime | 在控制面边界提交持久事实并取得恢复 History | `src/agent/mod.rs` — `Agent::with_thread_store`, `persist_event` |
| Collaboration read-only view | 读取子方提交水位或离线显示事实，复验身份且不恢复执行 | `src/subagent_tools/view.rs` — `CollaborationView::read`；`src/subagent_catalog.rs` — `lookup_for_view` |
| CLI composition root | 创建、查看和恢复 JSONL Thread | `src/main.rs` — `run`, `run_thread_command` |

本轮新增回归入口：`src/thread_store/record.rs::compatibility_tests`、`src/thread_store/compatibility_tests.rs`。测试执行由集成树串行完成；Windows 原生文件占用/OneDrive/NTFS junction、日常双端 UI 和真实用户恢复体验仍需对应平台验证。
