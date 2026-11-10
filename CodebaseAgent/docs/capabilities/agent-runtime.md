# agent-runtime

## Quick Read

- **id**: `agent-runtime`
- **name**: Agent 确定性运行时
- **summary**: 驱动 Model—Tool 循环，组装并约束每个 Step 的供应商无关上下文，并维护生命周期、因果关系、上下文容量边界、可审计 Trace 和进程内实时观察投影。
- **scope**: 包含单个 Session 内的串行任务与 Turn/Step 执行、稳定 Agent instructions、独立规则上下文、当前 History 投影与 ToolSpec 的请求组装、Provider usage 锚定的 token 容量准入、独立字节安全门禁、同 Turn 自动压缩与独立手动模型压缩、批次内有界并行工具、协作式取消、可选模型请求期限与显式有界重试及非控制型运行观察者；不包含摘要质量判定、跨 Agent 调度或 Subagent。
- **entry_points**:
  - `Agent::run_turn`
  - `Agent::run_compaction`
  - `Agent::run_turn_with_cancellation`
  - `Agent::run_turn_with_steering`
  - `Agent::turn_input_handle`
  - `Model::sample`
  - `Agent::trace_records`
  - `Agent::with_run_observer`
  - `Agent::with_auto_compactor`
  - `Agent::with_model_retry_policy`
- **shared_with**:
  - `bounded-repository-access`
  - `durable-thread-recovery`
  - `cli-views`
  - [subagents](subagents.md)：独立子方复用公共循环、协作输入与协调工具执行边界；跨Turn驱动不归本能力拥有。
- **check_on_change**:
  - `AR-001`、`AR-002`、`AR-008`：循环、工具调用排序或 Call/Output 因果变化。
  - `AR-003`、`AR-004`、`AR-009`、`AR-011`：失败、上下文容量或批次边界变化。
  - `AR-005`、`AR-007`：生命周期归属、EventSequence 或 Trace 转换变化。
  - `AR-006`、`AR-012`、`AR-015`：模型等待阈值、请求期限、重试或实时观察投递变化。
  - `AR-014`、`AR-016`：取消后 worker、运行中输入、回执与逐消息完成。
  - 协作输入、请求覆盖反馈或协调工具变更时，同时复核[subagents验证入口](subagents.md#验证入口与影响面)，避免只覆盖单Agent路径。
- **verification**: 2026-09-29 是并行调度与恢复专项的既有记录，不覆盖后来新增全部能力；M0.5 的全库及定向执行范围见 [交付记录](../archive/2026-10-21-steer-delivery-and-experience.md)和 [TUI 验证边界](tui-conversation.md#verification-limits-and-history)。文档整理不构成重验。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `Agent::run_compaction` | 主动请求模型提前压缩 | `src/agent/tasks.rs` — `CompactTask`、`CompactionOutcome`；`tests/manual_compaction.rs` | 与Regular共用任务生命周期；输入、取消和结果语义归[任务契约](../contracts/TURN_CONTROL_CONTRACT.md#session-tasks)，远端原生压缩不包含在此入口 |
| `Agent::run_turn` | 接收一个自然语言请求 | `src/agent/mod.rs` — `Agent::run_turn` | 创建 Turn 并串行驱动多个 Step |
| `Model::sample` | 每个允许的模型请求 | `src/model/mod.rs` — `Model::sample` | 产品接入见 [model-services](model-services.md)，确定性替身用于测试 |
| `Agent::trace_records` | 测试或 Interface 获取当前 Turn 执行记录 | `src/agent/mod.rs` — `Agent::trace_records` | Trace 不回流给 Model |
| `Agent::with_run_observer` | Interface 需要在 Turn 返回前消费运行投影 | `src/agent/mod.rs` — `RunObserver`, `RunObservation`, `Agent::with_run_observer` | 观察者不控制 Turn；本地工具详情不进入核心 Trace |
| `Agent::with_thread_store` | 新 Session 绑定已有或新建的持久 Thread | `src/agent/mod.rs` — `Agent::with_thread_store` | 注入重建 History，并校验 Thread 与 Repository Binding |

## Current Rules

### AR-001: Agent owns the loop

Agent 决定何时请求 Model、记录 Call、执行工具、记录 Output，以及继续、完成或失败 Turn；Model 和 History 不反向控制生命周期。

成功 Turn 由运行时测量单调时长，普通和 Steer 入口均通过 `FinalAnswer::elapsed_ms` 交付，并随成功终态保存；不从模型正文、单个请求日志或 UI 刷新推算。证据：`tests/turn_elapsed.rs::successful_turn_persists_elapsed_metadata_without_changing_answer`，包含真实等待计时与新旧日志恢复。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`
- test: `tests/m1_2_tool_loop.rs` — `agent_records_call_before_output_and_samples_again`

### AR-002: Call/Output causality is enforced

Agent 在执行工具前生成并记录内部 CallId；History 拒绝重复 Call、未知 Output 和重复 Output。ProviderCallId 只保存供应商关联，不替代内部身份。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`; `src/history/mod.rs` — `InMemoryHistory::append_call_batch`, `InMemoryHistory::append_output`
- test: `tests/m1_2_tool_loop.rs` — `repeated_provider_call_id_does_not_reuse_the_agent_owned_call_id`

### AR-003: Tool failure is recoverable

工具失败形成 FunctionCallOutput 并进入下一次模型请求，不直接产生 TurnFailed；History 拒绝、Model 失败和上下文超限属于 Turn 失败。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`
- tests: `tests/m1_2_tool_loop.rs` — `recoverable_tool_failure_is_recorded_and_shown_to_the_model`; `tests/m1_1_minimal_loop.rs` — `agent_classifies_model_failure_and_preserves_diagnostics`

### AR-004: Turn continuation is not bounded by call counts

Turn 不设置模型请求次数或工具调用总次数门禁。模型继续提出工具调用时，完成批次并回传结果；旧入口在模型只返回最终回答时完成，显式 Steer 入口还按 AR-016 处理待消费输入与收尾竞争。临时上下文门禁在下一次请求前执行，超限不撤销此前真实 Call/Output。

**Evidence**:
- implementation: `src/agent/mod.rs` — `AgentLimits`, `Agent::run_turn`
- tests: `tests/turn_continuation.rs` — `continues_past_former_request_and_tool_limits_until_the_model_finishes`, `a_large_batch_is_not_rejected_by_the_former_tool_limit`

### AR-005: Trace order and lifecycle scope are separate

ThreadId/SessionId 由创建或恢复生命周期的上层提供；Agent 生成 TurnId、StepId、CallId 和 EventSequence。生命周期 ID 只表达归属，Session 内递增的 EventSequence 表达执行顺序。

**Evidence**:
- implementation: `src/agent/mod.rs` — `SessionIdentity`, `TraceRecord`, `Agent::run_turn`
- test: `tests/lifecycle_trace.rs` — `trace_records_keep_session_order_while_turn_and_step_ids_follow_their_scopes`

### AR-006: Model waiting and request deadline have different meanings

达到等待阈值时立即记录并投递 `ModelWaitThresholdReached`；模型仍可继续运行，该事件先于同一 Step 后续结果，重试期间也只记录一次。达到覆盖尝试和退避的总期限才产生 `DeadlineExceeded` 并失败 Turn。未配置 timing 的确定性模型保持无墙钟期限，也不能启用重试策略。

**Evidence**:
- implementation: `src/agent/mod.rs` — `ModelRequestTiming`, `sample_model`
- tests: `tests/model_request_timing.rs` — 全部命名测试；`tests/m4_0_live_observation.rs` — `wait_threshold_is_observed_while_the_model_request_is_still_running`

### AR-007: Core Trace records transitions, not activity volume

核心 Trace 为生命周期和控制面状态转换各记录一次事件，不记录 token、SSE chunk、文件行、逐扫描项、工具参数或工具 Output。Model 失败可附带供应商无关的低基数原因码，但不复制原始诊断或 Provider 正文。工具参数和有界 Output 只可作为本地运行详情投影。

**Evidence**:
- implementation: `src/agent/mod.rs` — `TraceEvent`, `TraceRecord`; `src/model/mod.rs` — `ModelErrorReason`
- tests: `tests/m1_1_minimal_loop.rs` — `agent_classifies_model_failure_and_preserves_diagnostics`; `tests/m4_0_live_observation.rs` — `local_tool_details_are_observed_without_entering_the_core_trace`

### AR-008: A model tool response remains one ordered history batch

Agent 为批次中每个调用分配内部 CallId，再由 History 原子记录整个 FunctionCallBatch；只有写入成功后才依注册能力和上限按 Provider 顺序准入。普通工具失败形成 Output，但不取消同批兄弟调用；下一次模型请求等待整个批次处理完成。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`; `src/history/mod.rs` — `FunctionCallBatch`, `InMemoryHistory::append_call_batch`
- tests: `tests/multiple_tool_calls.rs` — `records_one_model_batch_then_executes_every_call_serially_in_model_order`, `a_recoverable_failure_does_not_cancel_later_calls_in_the_batch`

### AR-009: Tool batches have bounded concurrency and ordered history

AgentLimits 接受正数并发上限；Shared 调用可以真实重叠，空位按输入顺序补充。未声明能力的工具默认 Exclusive；独占队首阻止后续 Shared 越过。完成事件按 Agent 接受结果的顺序产生，并行批次的 Output 在整批收口后按原 Call 顺序提交。上限为 1 时仍逐项执行和提交。CLI/TUI 默认上限为 2，应用启动时从 `config.json` 的 tools 配置读取；实际执行容量默认 max(2, N)，可通过文件覆盖且不能小于批次上限。托管 TUI 跨会话共享执行域。

**Evidence**:
- implementation: `src/agent/mod.rs` — `AgentLimits`; `src/agent/tool_batch.rs` — `Agent::run_tool_batch`; `src/tools/mod.rs` — `ToolConcurrency`, `ToolExecutor::concurrency`
- implementation: `src/main.rs` — `execution_limits`, `run_managed_tui`; `src/app_config.rs` — `AppConfig::load`, `AppConfig::execution_runtime`
- tests: `src/main.rs` — `scheduling_settings_are_not_command_line_options`, `configured_parallel_limits_reach_runtime_and_trace`; `src/app_config.rs` — 配置校验和文件加载测试
- tests: `tests/parallel_tool_scheduling.rs` — `shared_overlap_refills_a_slot_and_keeps_history_in_call_order`, `a_limit_of_three_reaches_three_real_workers`, `an_exclusive_head_prevents_later_shared_calls_from_bypassing_it`, `limit_one_preserves_serial_execution_with_the_same_gate_fixture`
- tests: `tests/parallel_tool_scheduling.rs` — `registered_capabilities_control_same_and_different_tool_names`（同名/异名按注册能力准入）, `exclusive_barrier_waits_for_both_shared_calls_then_reopens_parallel_admission`（独占队首公平性、成功/失败后重新并行）, `cancellation_skips_a_waiting_exclusive_and_every_call_behind_it`（等待独占期间取消）

调度观察通过 `ToolQueued` 记录位置、能力、批次上限与执行域容量，通过 `ToolAdmitted` 记录已接纳调用及批次在途数。Step 作用域标识批次；完成顺序与 Output 提交顺序分别由 `ToolFinished`、`OutputRecorded` 保留。入队、准入不宣称 OS 调度时间或耐久结果。

- implementation: `src/agent/tool_batch.rs` — `Agent::run_tool_batch`; `src/agent/mod.rs` — `TraceEvent`
- tests: `tests/parallel_tool_scheduling.rs` — `shared_overlap_refills_a_slot_and_keeps_history_in_call_order`, `cancellation_after_b_completion_preserves_b_and_does_not_start_c`; `tests/turn_cancellation.rs` — `orphaned_workers_use_finite_capacity_and_a_new_call_fails_explicitly`

### AR-010: Model context is assembled separately from History

Agent的`model_instructions`仅返回编译时嵌入的`src/prompts/coding.md`；宿主能力/权限说明改由[World State](world-state.md)历史事实承接。当前`InstructionSnapshot`仍经独立`ModelRequest.instruction_context`携带。模型适配器将规则投影为对话History之前的user角色消息，保留来源、作用域和截断状态，不拼入基础system正文。普通采样、Skills准备、压缩候选、压缩器及恢复容量投影使用同一完整请求来源，计量不能省略规则或实际宿主状态正文。

应用在Session装配时加载CBA全局规则与项目祖先链，ToolRegistry持有固定快照，`ToolExecutor::project_instructions`与权限上下文分离，父子工具包装转发同一接口。用户级`project_instructions.root_markers`和`fallback_filenames`分别配置项目发现根与备用规则文件名，候选顺序随快照提供给模型；全局候选仍固定。子方继承父方全局快照及发现策略，项目部分按自己的环境重新读取；发现、候选、预算及生效时机只由[项目规则契约](../contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)定义。主会话截断经本地Session元数据提供启动提示，该提示不写入History或Thread。子方创建或从Unloaded恢复时，成功工具结果的可选`instruction_truncation`携带有界来源诊断，沿现有Output和工具详情展示，不额外保证独立UI通知；无截断或已加载子方的普通followup结果保持原样。

History不保存基础instructions、规则快照或渲染后的user规则消息；显式checkpoint摘要作为非对话型替代上下文进入投影，而不是伪装成用户或助手消息。默认编码行为以[行为契约](../contracts/BEHAVIOR_CONTRACT.md#default-coding-behavior)为准；投影及确定性测试不等于真实模型已经遵守项目规则或完成任务验收。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`, `Agent::model_instructions`; `src/prompts/coding.md`; `src/agent/skills.rs`; `src/agent/turn_context.rs`; `src/compaction.rs` — `ModelCompactor::compact`
- implementation: `src/project_instructions.rs` — `InstructionSnapshot`, `load_global`, `load_project`, `GlobalInstructionSource`; `src/tools/mod.rs` — `ToolRegistry::with_global_instruction_source`, `ToolRegistry::with_project_instructions`
- contract: `src/model/mod.rs` — `ModelRequest::with_instruction_context`, `ModelRequest::encoded_size_bytes`; `src/model/chat.rs`; `src/model/history_projection.rs` — `responses_request_input`
- test: `tests/model_tool_specs.rs` — `agent_supplies_the_same_instructions_and_tool_view_to_each_model_step`
- tests: `tests/run_command.rs` — `editing_and_command_instructions_are_both_visible`; `tests/skills_runtime.rs` — `explicit_skill_capacity_check_includes_tool_instructions`; `tests/skills_compaction.rs` — `repeated_actual_compaction_preserves_clues_and_rereads_latest_body`（各次容量估算包含工具上下文）
- tests: `src/model/history_projection_tests.rs` — `instruction_context_is_a_user_message_before_history_in_custom_and_sdk_requests`, `instruction_context_precedes_native_history_without_rewriting_call_output_pairs`, `instruction_context_counts_toward_canonical_and_wire_capacity`; `src/model/siwc/tests.rs` — `instruction_context_is_a_separate_user_message_for_native_responses`; `src/compaction.rs` — `instruction_context_survives_tool_free_compactor_request`
- tests: `tests/instruction_discovery.rs` — `project_chain_is_root_to_cwd_without_expanding_workspace_write_access`, `nearest_marker_stops_discovery_and_git_pointer_file_is_a_marker`, `no_project_marker_loads_only_cwd`, `project_override_wins_even_when_empty_and_directories_are_not_candidates`, `global_override_is_preferred_but_empty_override_falls_back`, `shared_project_budget_marks_truncated_and_unread_sources_without_invalid_utf8`, `read_denial_stops_loading_without_falling_back_or_changing_permissions`
- tests: `tests/project_instructions.rs` — `root_rules_reach_each_request_without_becoming_history_or_permission_facts`, `restored_session_uses_current_rules_instead_of_persisting_the_old_snapshot`, `invalid_text_is_rejected_and_project_budget_truncation_is_explicit`, `project_rules_obey_read_permissions_including_after_permissions_are_replaced`, `global_rules_precede_project_rules_and_children_inherit_the_applied_global_snapshot`, `inherited_global_rules_check_original_target_permissions_without_rereading_the_file`, `project_rules_count_toward_capacity_before_sampling`, `compaction_keeps_project_rules_outside_the_replaced_history`
- tests: `src/model_runtime.rs` — `instruction_sources_apply_to_parent_child_and_reopened_sessions`, `instruction_sources_truncation_has_a_localized_visible_notice`; `src/tui.rs` — `instruction_sources_notice_is_visible_without_becoming_conversation_history`; `src/subagent_tools.rs` — `project_rules_survive_parent_and_child_tool_wrappers`（应用装配、本地提示与父子转发）
- test: `src/subagent_tools/recovery_tests.rs` — `child_instruction_truncation_is_reported_on_spawn_and_unloaded_followup`（子方新装配的截断状态经创建/恢复结果回流）

### AR-011: Context capacity is admitted before Model sampling

`AgentLimits` 必须提供正数字节安全上限，并可配置供应商无关的 `TokenContextPolicy`。Agent 在每次 Model sampling 前取得 adapter 对完整请求的 token 估算：首个请求或 checkpoint 后使用完整估算；收到 Provider usage 后，以该 input token 数加后续请求估算差值形成 hybrid 数值。达到 token 阈值时可以先执行 AR-013；超过 window 减输出预留后的输入容量时记录 `ContextTokenLimitReached`、持久化 `TurnFailed(context_limit)`，且不调用 Model。规范 JSON 字节门禁独立保留，只防止异常序列化体积。

**Evidence**:
- implementation: `src/model/mod.rs` — `ModelRequest::encoded_size_bytes`; `src/agent/turn_context.rs` — `check_request_capacity`、`should_auto_compact`
- tests: `tests/m3_3_context_compaction.rs` — `oversized_request_fails_before_model_sampling_and_persists_a_terminal`; `tests/turn_continuation.rs` — `growing_context_stops_before_resampling_and_preserves_the_completed_batch`

### AR-013: Inline automatic compaction is bounded and durable

模型返回工具调用后，现有 loop 本身表达还需要下一 Step。若下一次完整请求达到显式阈值，Agent 每个容量检查点最多接受一个 Compactor 候选；候选摘要必须非空、确实缩减请求并通过硬上限。`sample_compactor` 复用显式请求计时和重试配置，但为本次压缩独立启动期限，只对结构化且可重试的模型错误再次尝试；`ModelCompactor` 不自行重试。候选返回即退出请求重试边界，校验或提交失败不会重发。Agent 先将 checkpoint 持久化，再替换运行态 History，并在原 Turn 中继续采样。最终请求失败、无有效缩减或缩减后仍超限分别稳定终止；无效候选不写 checkpoint。活跃 Turn checkpoint 后崩溃时，恢复从 replacement history 开始，只修复 checkpoint 后的未完成事实。具体尝试和取消规则由 [Turn 控制契约](../contracts/TURN_CONTROL_CONTRACT.md#compaction-request-retry)拥有。

低敏感 Trace 记录压缩开始、重试安排／开始、一次等待阈值、成功或稳定失败原因；总期限超时使用 `RequestDeadlineExceeded`，与取消区分。成功事件只在 checkpoint 持久化和运行态替换完成后产生，携带前后 History/token/字节计数与 checkpoint sequence；摘要正文与模型诊断不进入 Trace。下一次 `ModelRequested` 证明原 Turn 已继续采样。

**Evidence**:
- implementation: `src/compaction.rs` — `ModelCompactor`, `CompactionError`; `src/agent/mod.rs` — `Agent::with_auto_compactor`, `sample_compactor`; `src/agent/turn_context.rs` — `compact_before_next_step`; `src/thread_store.rs` — checkpoint validation and replay
- tests: `tests/m3_4_auto_compaction.rs` — 全部命名测试，包括压缩开始、成功、继续采样顺序和失败原因；`tests/m3_2_crash_recovery.rs` — `inline_checkpoint_survives_a_crash_before_the_turn_terminal`
- tests: `src/agent/mod.rs` — `checkpoint_write_failure_never_resamples_and_requires_recovery`；`tests/m3_4_auto_compaction.rs` — 错误分类、共享期限、退避及请求中取消、候选校验与 checkpoint 两侧的取消边界

### AR-012: Live observation cannot control the Turn

Agent 先把 TraceRecord 写入当前 Turn 的内存 Trace，再把同一记录交给可选 RunObserver。观察投递错误被隔离，不能改变 Turn 结果、History、持久 Thread 或事件序号；工具详情使用同一生命周期与 CallId 关联，但不是新的事实来源。

**Evidence**:
- implementation: `src/agent/mod.rs` — `RunObserver`, `RunObservation`, `record_trace_into`, `Agent::observe_run`
- tests: `tests/m4_0_live_observation.rs` — `observer_delivery_failure_does_not_change_the_turn_result_or_memory_trace`, `local_tool_details_are_observed_without_entering_the_core_trace`

### AR-014: Cooperative cancellation stops at fact boundaries

每个 Turn 可使用独立的 `TurnCancellation`。模型和压缩等待响应取消并丢弃未接受的结果。工具调用在受监督的独立任务中执行；取消时，已收到的结果提交真实 Output，尚未确认结果的调用提交 `CallAbortedResultUnconfirmed` 错误 Output，未启动的同批 Call 提交 `CallSkippedDueToCancellation` 错误 Output，然后提交 `TurnCancelled`。迟到结果不能改写事实；新 Turn 可在旧任务仍运行时开始。执行域默认实际容量为 max(2, 配置并发上限)，也可注入显式容量的共享 `ToolExecutionRuntime`；托管 TUI 跨会话共享它。监督线程持有任务并 join 确认退出后释放容量，snapshot 提供运行、取消请求、清理完成、迟到结果和 panic 计数。耗尽时新 Call 得到 `ToolExecutionCapacityExceeded`，互斥冲突时得到 `ToolExecutionConflict`，均不无限等待。同步阻塞 I/O 不保证立即终止；取消不会撤销已提交事实，也不新增模型轮询接口。

**Evidence**:
- implementation: `src/agent/mod.rs` — `TurnCancellation`, `Agent::run_turn_with_cancellation`, `Agent::with_tool_execution_runtime`; `src/agent/tool_batch.rs` — `Agent::run_tool_batch`; `src/tools/execution.rs` — `ToolExecutionRuntime`, `supervise_workers`; `src/main.rs` — `run_managed_tui`
- tests: `tests/tool_execution_lifecycle.rs` — `cancelled_worker_remains_owned_across_agent_replacement_until_joined`; `src/tools/mod.rs` — `panicked_worker_is_joined_and_capacity_is_reusable`, `supervision_outlives_the_last_runtime_handle`
- tests: `tests/parallel_tool_scheduling.rs` — `cancellation_after_b_completion_preserves_b_and_does_not_start_c`, `cancellation_after_refill_closes_c_as_started_not_skipped`; `src/tools/mod.rs` — `dropping_a_receiver_does_not_release_worker_exclusivity`, `exclusive_cannot_bypass_unfinished_shared_work`
- tests: `tests/turn_cancellation.rs` — `cancellation_does_not_wait_for_a_running_tool_or_accept_its_late_result`, `orphaned_workers_use_finite_capacity_and_a_new_call_fails_explicitly`, `cancelled_batch_recovers_without_replaying_or_marking_calls_unknown`, `committed_success_or_failure_survives_repeated_cancellation_and_observer_failure`, `cancellation_after_batch_commit_skips_every_tool_before_start`; `src/agent/mod.rs` — `cancellation_terminal_write_failure_stops_the_session_and_recovers_as_interrupted`

Windows 内部受限进程接入通过 `MxcExecutionAdapter` 和资源拥有型 `ManagedToolJob` 复用执行域。正常结果在资源确认、线程退出和容量释放后交付；未确认结果可以提前交付一次，但不释放占位。managed panic 或显式 quarantine 保守保留占位；旧普通 Worker 的 panic 回收行为不变。应用退出调用 `request_shutdown` 关闭新准入并请求清理。默认 ToolRegistry 不注册模型执行工具。

- implementation: `src/restricted_execution.rs` — `MxcExecutionAdapter`, `run_owned`; `src/tools/execution.rs` — `ToolResultPublisher`, `request_shutdown`
- tests: `src/restricted_execution.rs` — `timeout_and_query_error_report_before_cleanup_without_releasing_capacity`; `src/tools/execution.rs` — `early_result_does_not_release_capacity_or_conflict_and_shutdown_reaches_owner`, `managed_panic_keeps_capacity_quarantined`, `explicit_quarantine_survives_normal_worker_return`
- native integration: `tests/restricted_execution_mxc.rs` — `real_mxc_runs_through_agent_worker_and_commits_output`，真实 Agent/Worker 调用、exit 1、超时回收与唯一 Output。维护、部署及验证边界见[内置 MXC crate 接入说明](../../crates/restricted-execution-mxc/docs/codebase-agent-integration.md)。
### AR-015: Model retry stays within one Step and one deadline


显式配置 `ModelRetryPolicy` 时，Agent 对同一 `ModelRequest` 的可重试故障最多尝试指定次数，退避逐次加倍；策略必须与 `ModelRequestTiming` 同时存在。生产入口配置最多 3 次尝试和 1 秒起始退避。`RateLimited` 可重试；`Unavailable` 和 `DeadlineExceeded` 仅在 adapter 明确标记为临时故障时可重试；认证、请求拒绝及无效响应永不重试。一次 Step 只记录一次 `ModelRequested`，重试计划和开始仅产生包含尝试序号、稳定错误类别与等待时长的 Trace。总期限及等待阈值不随尝试重置；取消阻断退避和后续尝试。完整响应交给 Agent 后的提交失败不重发；工具 Call 和崩溃恢复不复用本策略。压缩请求使用同一配置值，但在独立请求边界内执行，见 `AR-013`。

**Evidence**:
- implementation: `src/agent/mod.rs` — `ModelRetryPolicy`, `sample_model`; `src/model/mod.rs` — `ModelError::is_retryable`; `src/agent/model_sampling.rs` — `sample_step`; `src/main.rs` — production composition
- tests: `tests/model_retry.rs` — 请求一致性、分类、期限、取消与策略校验；`src/agent/mod.rs` — `failed_call_batch_persistence_does_not_advance_runtime_history`

### AR-016: Explicit running input and per-message completion

显式库入口可在模型/工具等待中按预期 Turn 接收带身份输入，下一边界记录并纳入请求；完整回答可提交后继续同 Turn，极晚输入只保留记录。正常 TUI 已接入该入口，Queue 与客户端回执协调由 [tui-conversation](tui-conversation.md)拥有；早期单次 ask/trace 入口已退役。旧句柄在执行结束后拒绝提交，失败保存剩余输入，取消不为未记录输入制造回执。

**Evidence**:
- implementation: `src/agent/turn_input.rs`; `src/agent/mod.rs` — `run_turn_input`, `run_turn_steps`, `record_turn_input`
- tests: `tests/turn_steering.rs`（工具 gate、目标拒绝、去重、极晚记录、重试快照与压缩交界）；`tests/steer_runtime_edges.rs`（回答后续跑、取消与失败）
- test: `agent::tests::steer_submission_and_answer_receipts_follow_durable_commit_and_fail_stop`（输入/回答/终态提交失败）
- 验证范围：库入口与 TUI 集成证据见 [M0.5 交付记录](../archive/2026-10-21-steer-delivery-and-experience.md)；客户端后续合并重提的 26 项定向测试不冒充运行时全库重验。


## Impact Surface

| Change area | Recheck |
| --- | --- |
| Agent 循环与模型输出 | `AR-001`, `AR-003`, `AR-016` |
| 取消、运行中输入与逐消息提交 | `AR-014`, `AR-016`；durable-thread-recovery DTR-011/012；tui-conversation CV-011 |
| ModelRequest 上下文与 History | `AR-002`, `AR-010` |
| 上下文容量与自动压缩 | `AR-011`, `AR-013` |
| 工具批次与持续执行 | `AR-004`, `AR-008`, `AR-009` |
| 请求期限、重试与终止 | `AR-004`, `AR-006`, `AR-015` |
| Trace 生命周期、实时观察与转换 | `AR-005`, `AR-006`, `AR-007`, `AR-012` |
| 真实仓库运行闭环 | `AR-001`, `AR-003`；仓库边界另见 `bounded-repository-access` |

## Shared Rules Dependency

| Shared boundary | Canonical rules |
| --- | --- |
| Repository Binding 只读边界 | [`bounded-repository-access`](bounded-repository-access.md): `RR-001`–`RR-005` |
| 用户/操作者视图隔离 | [TUI](tui-conversation.md) 与观测契约（早期CLI输出已退役） |
| 持久事实提交与恢复 | [`durable-thread-recovery`](durable-thread-recovery.md): `DTR-002`, `DTR-003` |

## Uncertainties

- DeepSeek adapter 当前请求估算使用 Provider 局部的字符/token 保守比例与结构开销，还不是与 chat template 完全一致的精确 tokenizer；因此 Trace 必须标记 `estimated` 或 `hybrid`，不得展示为实测值。未来替换 Provider 或接入精确 tokenizer 只修改 adapter/profile，不改变 Agent 的预算与 checkpoint 控制流。

## Known Consumers

| Consumer | Usage | Evidence |
| --- | --- | --- |
| CLI composition root | 组装 Model、ToolRegistry、上下文门禁和 SessionIdentity | `src/main.rs` — `run`, `CliArguments::parse` |
| 本地观测 TUI | 消费 Trace 和工具详情；输入/取消经独立控制入口提交，观察者不反向控制 Turn | `src/tui.rs` — `ChannelObserver`, `run_loop`, `TuiState::observe` |
