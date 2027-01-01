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
- **verification**: 2026-09-29 是并行调度与恢复专项的既有记录，不覆盖后来新增全部能力；M0.5 的全库及定向执行范围见 交付记录和 [TUI 验证边界](tui-conversation.md#verification-limits-and-history)。文档整理不构成重验。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `Agent::run_compaction` | 主动请求模型提前压缩 | `src/agent/tasks.rs` — `CompactTask`、`CompactionOutcome`；`tests/manual_compaction.rs` | 与Regular共用任务生命周期；输入、取消和结果语义归[任务契约](../docs/contracts/TURN_CONTROL_CONTRACT.md#session-tasks)，远端原生压缩不包含在此入口 |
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

每次采样尝试独立启动等待阈值和请求期限；达到等待阈值时立即记录并投递 `ModelWaitThresholdReached`，本次尝试只提示一次，模型仍可继续运行。下一次重试重新获得完整请求预算，退避不占下一次尝试的期限；单次尝试超时产生 `DeadlineExceeded`，与用户取消分别处理。未配置 timing 的确定性模型保持无墙钟期限，也不能启用重试策略。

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

### AR-009: Tool capabilities determine concurrency; history retains Call order

AgentLimits 接受可选正数并发上限；普通 Step 默认按能力调度，没有通用数字门槛。Shared 调用可以真实重叠，按输入顺序准入。未声明能力的工具默认 Exclusive；独占队首阻止后续 Shared 越过。完成事件按 Agent 接受结果的顺序产生，并行批次的 Output 在整批收口后按原 Call 顺序提交。上限为 1 时仍逐项执行和提交。应用启动时读取 `config.json` 的可选 tools 配置，两种额度各自生效，均显式时执行容量不能小于批次上限。跨会话继续共享监管事实，默认不共享普通执行池；显式容量可启用共享保护。

**Evidence**:
- implementation: `src/agent/mod.rs` — `AgentLimits`; `src/agent/tool_batch.rs` — `Agent::run_tool_batch`; `src/tools/mod.rs` — `ToolConcurrency`, `ToolExecutor::concurrency`
- implementation: `src/main.rs` — `execution_limits`, `run_managed_tui`; `src/app_config.rs` — `AppConfig::load`, `AppConfig::execution_runtime`
- tests: `src/main.rs` — `scheduling_settings_are_not_command_line_options`, `configured_parallel_limits_reach_runtime_and_trace`; `src/app_config.rs` — 配置校验和文件加载测试
- tests: `tests/parallel_tool_scheduling.rs` — `shared_overlap_refills_a_slot_and_keeps_history_in_call_order`, `a_limit_of_three_reaches_three_real_workers`, `an_exclusive_head_prevents_later_shared_calls_from_bypassing_it`, `limit_one_preserves_serial_execution_with_the_same_gate_fixture`
- tests: `tests/parallel_tool_scheduling.rs` — `registered_capabilities_control_same_and_different_tool_names`（同名/异名按注册能力准入）, `exclusive_barrier_waits_for_both_shared_calls_then_reopens_parallel_admission`（独占队首公平性、成功/失败后重新并行）, `cancellation_skips_a_waiting_exclusive_and_every_call_behind_it`（等待独占期间取消）

调度观察通过 `ToolQueued` 记录位置、能力、批次上限与执行域容量，通过 `ToolAdmitted` 记录已接纳调用及批次在途数。Step 作用域标识批次；完成顺序与 Output 提交顺序分别由 `ToolFinished`、`OutputRecorded` 保留。入队、准入不宣称 OS 调度时间或耐久结果。

- implementation: `src/agent/tool_batch.rs` — `Agent::run_tool_batch`; `src/agent/mod.rs` — `TraceEvent`
- tests: `tests/parallel_tool_scheduling.rs` — `shared_overlap_refills_a_slot_and_keeps_history_in_call_order`, `cancellation_after_b_completion_preserves_b_and_does_not_start_c`; `tests/turn_cancellation.rs` — `orphaned_workers_retain_explicit_capacity_until_they_exit`

### AR-010: Model context is assembled separately from History

Agent 的 `model_instructions` 只给固定编码指令；权限和能力仍来自 [World State](world-state.md)。项目规则每个新任务轮冻结，规范和适配器容量均计入真正投影的正文。只在有效规则版本的位置单列 user 消息，不再前置拼接。冷恢复不能验证或重建旧规则时重新基线，不持久化规则正文，也不伪造用户提交。

应用装配时准备合法来源及启动提示，ToolRegistry 仍和权限上下文分离。子方首轮沿用正在委派的父轮之全局快照并复验，后续用原宿主授权的应用目录重读；项目发现与作用域仍遵守[项目规则](project-instructions.md#行为规则)。普通采样、显式 Skills、摘要与申请容量共用有效规则。子方创建或恢复的有界截断提示依旧走工具结果，不新增规则正文事件。

压缩摘要是非对话替代上下文。投影正确与确定性覆盖不等于真实模型遵守规则或完成任务验收。

**Evidence**:
- implementation: `src/agent/mod.rs` — `Agent::run_turn`, `Agent::model_instructions`; `src/prompts/coding.md`; `src/agent/skills.rs`; `src/agent/turn_context.rs`; `src/compaction.rs` — `ModelCompactor::compact`
- implementation: `src/project_instructions.rs` — `InstructionSnapshot`, `load_global`, `load_project`, `GlobalInstructionSource`; `src/tools/mod.rs` — `ToolRegistry::with_global_instruction_source`, `ToolRegistry::with_project_instructions`
- contract: `src/model/mod.rs` — `ModelRequest::project_rule_guidance`, `ModelRequest::encoded_size_bytes`; `src/model/chat.rs`; `src/model/history_projection.rs` — `responses_request_input`
- test: `tests/model_tool_specs.rs` — `agent_supplies_the_same_instructions_and_tool_view_to_each_model_step`
- tests: `tests/run_command.rs` — `editing_and_command_instructions_are_both_visible`; `tests/skills_runtime.rs` — `explicit_skill_capacity_check_includes_tool_instructions`; `tests/skills_compaction.rs` — `repeated_actual_compaction_preserves_clues_and_rereads_latest_body`（各次容量估算包含工具上下文）
- tests: `model::project_rule_projection_tests`, `model::prefix_wire_baseline`, `tests/project_rule_prefix_lifecycle.rs`; `src/model/siwc/tests.rs` 的原生回环规则预算和重放; `src/compaction.rs` 的规则投影及标准摘要边界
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

模型返回工具调用后，loop 表达还需要下一 Step；下一次完整请求达到显式阈值时可自动摘要。摘要请求不携带无关工具定义。`sample_compactor` 复用请求计时和有界重试配置，每次尝试独立计时；只对结构化、可重试的模型错误重复尝试。各失败尝试的实际用量独立持久化，最终候选及失败也保留供应方已报告用量，不作为普通上下文锚点。

`ModelCompactor` 在已知预算内先缩短长工具输出、再以完整调用组裁掉最早源历史；供应方明确报告摘要源超限时，另允许至多一次更小源重试。这不是瞬时错误重试，两个实际回执汇总计量；缩源重试被取消或超时时仍保留已取得的首笔用量。自定义 Compactor 可自行处理预算，旧模型降档摘要仍必须能核对原模型输入容量。Responses 原生历史切到不支持原生续接的模型时，剥离不透明状态、保留公开文字与真实工具事实，降为通用文本摘要并建立新上下文。

候选必须非空并满足硬容量。通常要求有效缩减；可选近期尾部导致无效时，先重建纯摘要替换，不重复采样，原始用户输入与执行交接仍保留。尾部同时进入摘要源，不能悄悄丢弃模型未见过的保留片段。远端已拒绝原输入时，本地估算不再作为严格缩减依据：摘要替换满足输入容量即可接受。无效候选或提交失败不重发模型请求。checkpoint 先持久化，再安装 History，并在原 Turn 继续；持久化前取消不安装候选，成功落盘后不回滚事实。

低敏感 Trace 记录开始、重试安排／开始、每次尝试等待提示、成功或稳定失败原因；单次期限超时使用 `RequestDeadlineExceeded`，与取消区分。成功事件只在 checkpoint 和运行态替换完成后产生，携带前后 History/token/字节计数及 checkpoint sequence；正文与原始模型诊断不进入 Trace。读取压缩来源失败不永久锁死会话，关键写入失败仍按恢复契约处理。尝试及取消规则见 [Turn 控制契约](../docs/contracts/TURN_CONTROL_CONTRACT.md#compaction-request-retry)。

**Evidence**:
- implementation: `src/compaction.rs` — `ModelCompactor`, `CompactionError`; `src/agent/mod.rs` — `Agent::with_auto_compactor`, `sample_compactor`; `src/agent/turn_context.rs` — `compact_before_next_step`; `src/thread_store.rs` — checkpoint validation and replay
- tests: `tests/m3_4_auto_compaction.rs` — 全部命名测试，包括压缩开始、成功、继续采样顺序和失败原因；`tests/m3_2_crash_recovery.rs` — `inline_checkpoint_survives_a_crash_before_the_turn_terminal`
- tests: `src/agent/mod.rs` — `checkpoint_write_failure_never_resamples_and_requires_recovery`；`tests/m3_4_auto_compaction.rs` — 错误分类、单次尝试期限、有界退避及请求中取消、候选校验与 checkpoint 两侧的取消边界
- tests: `src/compaction.rs` — 跨协议摘要、预算裁源、工具配对、超限重试及取消后的用量；`src/agent/context_compaction.rs::fallback_tests` — 无效尾部退纯摘要、远端超限下等估算可接受；`tests/responses_state.rs` — 不支持原生续接的模型仍可建立通用摘要 checkpoint

### AR-012: Live observation cannot control the Turn

Agent 先把 TraceRecord 写入当前 Turn 的内存 Trace，再把同一记录交给可选 RunObserver。观察投递错误被隔离，不能改变 Turn 结果、History、持久 Thread 或事件序号；工具详情使用同一生命周期与 CallId 关联，但不是新的事实来源。

**Evidence**:
- implementation: `src/agent/mod.rs` — `RunObserver`, `RunObservation`, `record_trace_into`, `Agent::observe_run`
- tests: `tests/m4_0_live_observation.rs` — `observer_delivery_failure_does_not_change_the_turn_result_or_memory_trace`, `local_tool_details_are_observed_without_entering_the_core_trace`

### AR-014: Cooperative cancellation stops at fact boundaries

每个 Turn 可使用独立的 `TurnCancellation`。模型和压缩等待响应取消并丢弃未接受的结果。工具调用在受监督的独立任务中执行；取消时，已收到的结果提交真实 Output，尚未确认结果的调用提交 `CallAbortedResultUnconfirmed` 错误 Output，未启动的同批 Call 提交 `CallSkippedDueToCancellation` 错误 Output，然后提交 `TurnCancelled`。迟到结果不能改写事实；新 Turn 可在旧任务仍运行时开始。托管应用跨会话保留 `ToolExecutionRuntime` 的关停、迟到结果和实际运行事实；默认普通互斥按 Thread，不设置固定容量。显式容量继续保护共享普通 Worker，已移交的命令仍被实际监管但不占普通容量。监督线程持有任务并 join 确认退出后释放容量，snapshot 提供运行、取消请求、清理完成、迟到结果和 panic 计数。耗尽时新 Call 得到 `ToolExecutionCapacityExceeded`，互斥冲突时得到 `ToolExecutionConflict`，均不无限等待。同步阻塞 I/O 不保证立即终止；取消不会撤销已提交事实，也不新增模型轮询接口。

**Evidence**:
- implementation: `src/agent/mod.rs` — `TurnCancellation`, `Agent::run_turn_with_cancellation`, `Agent::with_tool_execution_runtime`; `src/agent/tool_batch.rs` — `Agent::run_tool_batch`; `src/tools/execution.rs` — `ToolExecutionRuntime`, `supervise_workers`; `src/main.rs` — `run_managed_tui`
- tests: `tests/tool_execution_lifecycle.rs` — `cancelled_worker_remains_owned_across_agent_replacement_until_joined`; `src/tools/mod.rs` — `panicked_worker_is_joined_and_capacity_is_reusable`, `supervision_outlives_the_last_runtime_handle`
- tests: `tests/parallel_tool_scheduling.rs` — `cancellation_after_b_completion_preserves_b_and_does_not_start_c`, `cancellation_after_refill_closes_c_as_started_not_skipped`; `src/tools/mod.rs` — `dropping_a_receiver_does_not_release_worker_exclusivity`, `exclusive_cannot_bypass_unfinished_shared_work`
- tests: `tests/turn_cancellation.rs` — `cancellation_does_not_wait_for_a_running_tool_or_accept_its_late_result`, `orphaned_workers_retain_explicit_capacity_until_they_exit`, `cancelled_batch_recovers_without_replaying_or_marking_calls_unknown`, `committed_success_or_failure_survives_repeated_cancellation_and_observer_failure`, `cancellation_after_batch_commit_skips_every_tool_before_start`; `src/agent/mod.rs` — `cancellation_terminal_write_failure_stops_the_session_and_recovers_as_interrupted`

Windows 内部受限进程接入通过 `MxcExecutionAdapter` 和资源拥有型 `ManagedToolJob` 复用执行域。正常结果在资源确认、线程退出和容量释放后交付；未确认结果可以提前交付一次，但不释放占位。managed panic 或显式 quarantine 保守保留占位；旧普通 Worker 的 panic 回收行为不变。应用退出调用 `request_shutdown` 关闭新准入并请求清理。默认 ToolRegistry 不注册模型执行工具。

- implementation: `src/restricted_execution.rs` — `MxcExecutionAdapter`, `run_owned`; `src/tools/execution.rs` — `ToolResultPublisher`, `request_shutdown`
- tests: `src/restricted_execution.rs` — `timeout_and_query_error_report_before_cleanup_without_releasing_capacity`; `src/tools/execution.rs` — `early_result_does_not_release_capacity_or_conflict_and_shutdown_reaches_owner`, `managed_panic_keeps_capacity_quarantined`, `explicit_quarantine_survives_normal_worker_return`
- native integration: `tests/restricted_execution_mxc.rs` — `real_mxc_runs_through_agent_worker_and_commits_output`，真实 Agent/Worker 调用、exit 1、超时回收与唯一 Output。维护、部署及验证边界见[内置 MXC crate 接入说明](../docs/guides/mxc/codebase-agent-integration.md)。
### AR-015: Model retry stays within one Step with per-attempt deadlines

显式配置 `ModelRetryPolicy` 时，同一 `ModelRequest` 的瞬时故障最多尝试指定次数；策略必须与 `ModelRequestTiming` 同时存在。生产默认最多 3 次、起始退避 1 秒；指数退避加入 ±25% 随机抖动并以 30 秒封顶，不无限放大。`RateLimited` 可重试；`Unavailable`、`DeadlineExceeded` 仅在适配器标记为临时故障时重试；认证、本地拒绝、供应方请求拒绝与无效响应不走此策略。

一次 Step 只记录一次 `ModelRequested`；计划/开始事件携带真实尝试号、稳定分类及等待时长。每次尝试的期限与等待阈值重新启动，取消阻断当前等待、退避及后续尝试。每个已报告用量的失败尝试和最终结果按真实尝试号记账，不因缺报而重排或补零。完整响应交给 Agent 后的提交失败不重发；工具 Call 与崩溃恢复不复用采样重试。压缩独立使用相同策略，另有显式超限缩源边界，见 `AR-013`。

**Evidence**:
- implementation: `src/agent/mod.rs` — `ModelRetryPolicy`, `sample_model`; `src/model/mod.rs` — `ModelError::is_retryable`; `src/agent/model_sampling.rs` — `sample_step`; `src/main.rs` — production composition
- tests: `tests/model_retry.rs` — 请求一致性、分类、期限、取消与策略校验；`src/agent/mod.rs` — `failed_call_batch_persistence_does_not_advance_runtime_history`

### AR-016: Explicit running input and per-message completion

显式库入口可在模型/工具等待中按预期 Turn 接收带身份输入，下一边界记录并纳入请求；完整回答可提交后继续同 Turn，极晚输入只保留记录。正常 TUI 已接入该入口，Queue 与客户端回执协调由 [tui-conversation](tui-conversation.md)拥有；早期单次 ask/trace 入口已退役。旧句柄在执行结束后拒绝提交，失败保存剩余输入，取消不为未记录输入制造回执。

**Evidence**:
- implementation: `src/agent/turn_input.rs`; `src/agent/mod.rs` — `run_turn_input`, `run_turn_steps`, `record_turn_input`
- tests: `tests/turn_steering.rs`（工具 gate、目标拒绝、去重、极晚记录、重试快照与压缩交界）；`tests/steer_runtime_edges.rs`（回答后续跑、取消与失败）
- test: `agent::tests::steer_submission_and_answer_receipts_follow_durable_commit_and_fail_stop`（输入/回答/终态提交失败）
- 验证范围：库入口与 TUI 集成证据见 M0.5 交付记录；客户端后续合并重提的 26 项定向测试不冒充运行时全库重验。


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

### 独立编码效果回归入口

`clew eval` 默认通过确定性桩模型驱动真实 Agent、ToolRegistry 与离线验证器；显式 `--live --profile` 复用既有模型配置、生产模型与自动压缩路径，不另建供应商调用循环。每题隔离、失败继续，逐题 JSON/Markdown 指标及 baseline diff 由[轻量 Eval 指南](../docs/guides/coding-eval.md)维护；预算只影响该独立入口，不改变 AR-004。验证入口：`eval_harness::tests`；完整离线链显式 ignored，真实模型质量与平台未验边界不得由桩模型通过推定。

### AR-017: Deterministic lifecycle Hooks

生产会话通过 `SessionFactory` 绑定 `HookManager`；四事件、三来源、用户全局默认可信、项目内容哈希信任与热生效见 [Hooks 指南](../docs/guides/lifecycle-hooks.md)。PreToolUse 仅能收紧，阻断产出 not_started，正常 Call/Output 因果不变；Stop 可驱动有界多轮模型续修。异步钩子有界且不控制主流程。普通 Hook 故障不变成会话故障。

Evidence: `src/hooks/`、`src/agent/lifecycle_hooks.rs`、`tests/lifecycle_hooks.rs`。

## 交付前验证门禁

默认关闭。用户全局 `verify.json`（本地 Clew 数据根）与项目 `.clew/verify.json` 配置确定性检查；项目文件须按当前 SHA-256 内容显式信任，修改后失效。会话开关只改变是否检查，不扩大命令资源权限。常见 Cargo/npm/Python 命令仅作为候选，采纳保存后才成为配置。

只在本轮工作区有净文件改动、模型提出最终答复时执行。检查复用现有 `run_command` 授权、宿主 shell、沙箱、取消与进程回收边界，默认每命令 300 秒，可单独配置。失败输出以有界预览反馈模型，完整检查结果保存在本地验证证据目录。默认最多自动修正 2 次，配置 `maxRetries` 最低为 1；耗尽后保留代码并明确报告未通过，不自动回滚。

可选 `review` 使用独立模型上下文，只提供原始用户目标、本轮净 diff 与只读仓库工具。明确 `blocking_defect` 默认最多打回 1 次，`non_blocking_note` 不阻塞交付；无法完成审查会明确标为未验证，不冒称通过。此项会增加模型请求，不替代人工审查。

执行顺序是确定性检查 → 可选只读审查 → 用户 Stop Hook。检查和审查分别维护本轮预算，Stop Hook 继续使用既有独立预算；同一回合不会因重入重置。用户 Stop 取消正在进行的检查/审查。未开启、没有净变更的回合不增加命令或模型调用。

配置示例：
```json
{"enabled":false,"commands":[{"command":"cargo check --locked","timeout":300}],"maxRetries":2,"review":false,"reviewMaxRetries":1}
```

验证命令的 stdout/stderr 在现有受限执行读取通道中同步写入独立本地日志，不通过 shell 重定向或修改原命令。通常模型工具响应仍保留既有 2KiB 预览界限；验证证据额外给出完整日志路径。落盘/读取失败会保留失败事实，不冒称完整。用户可随时 Stop，已有进程组/Job Object 负责回收；验证本身不增加资源授权。纯问答或仅仓库读取工具的回合，即使同时出现外部文件变化，也不会因此触发检查。
