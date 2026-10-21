# cli-views

## Quick Read

- **id**: `cli-views`
- **name**: CLI 回答、诊断与 Thread 操作
- **summary**: 分离 ask 用户回答与 trace 操作者输出，提供 Thread 创建、只读查看、显式压缩和恢复入口。
- **scope**: CLI 参数、输出投影及生命周期入口；TUI 会话、输入和展示见 [tui-conversation](tui-conversation.md)，模型配置见 [model-services](model-services.md)。
- **entry_points**: `codebase-agent ask`、`trace`、`thread create/show/compact`、`--resume`
- **shared_with**: `agent-runtime`、`durable-thread-recovery`、`tui-conversation`、`model-services`
- **check_on_change**: 输出隔离 CV-001/002/005；事件投影 CV-003/006；装配 CV-004；Thread 命令 CV-007/008。
- **verification**: 沿用既有 CLI 证据；本次文档拆分未重跑测试。全库记录见 [TUI 验证边界](tui-conversation.md#verification-limits-and-history)。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `ask` | 用户需要代码问题的最终答案 | `src/main.rs` — `run` 的 `ask` 分支 | 成功时只写回答正文 |
| `trace` | 操作者需要恢复与执行事件和结束状态 | `src/main.rs` — `run` 的 `trace` 分支 | 恢复事件与每个 TraceRecord 各输出一行 JSON |
| `trace_json` | 将领域 TraceRecord 投影为 CLI JSON | `src/main.rs` — `trace_json` | 不改变事件语义 |
| `thread create` | 为绑定仓库创建空的持久 Thread | `src/main.rs` — `run_thread_command` | 使用 `create_new`，不覆盖现有日志 |
| `thread show` | 查看持久 Thread 身份、绑定、History 条目数和是否需要恢复 | `src/main.rs` — `run_thread_command` | 通过 `JsonlThreadStore::inspect` 只读投影，不创建 Session/Turn 或修复事实 |
| `thread compact` | 为 Thread 显式写入完整摘要 checkpoint | `src/main.rs` — `run_thread_command` | 需要 `--summary-file`，输出 checkpoint receipt |
| `ask/trace/tui --resume` | 在旧 Thread 上提出新问题 | `src/main.rs` — `run` | 使用日志绑定的仓库并生成新 SessionId |

## Current Rules

### CV-001: User output excludes observability data

`ask` 只输出最终回答或面向用户的稳定错误，不混入 TraceEvent、工具正文或底层模型诊断。

**Evidence**:
- implementation: `src/main.rs` — `run` 的 `ask` 分支, `project_ask`, `user_error`
- test: `src/main.rs` — `ask_projection_contains_only_the_successful_answer`; `tests/cli_views.rs` — `empty_configuration_requires_native_model_selection`


### CV-002: Operator output excludes conversation content

`trace` 输出结构化恢复事件、Agent 事件和结束状态，但不回显用户问题、工具正文、最终回答或底层模型诊断。`trace --resume` 先输出 store 报告的本次实际修复动作，再输出新 Session 的 Agent TraceRecord；Interface 不通过日志差异自行猜测动作。

**Evidence**:
- implementation: `src/main.rs` — `run` 的 `trace` 分支, `project_trace`, `recovery_trace_json`, `trace_json`
- test: `src/main.rs` — `trace_projection_keeps_success_events_and_scope_without_private_content`, `trace_exposes_a_safe_model_reason_without_the_raw_diagnostic`, `trace_projects_recovery_events_before_the_run_status`


### CV-003: Lifecycle fields survive projection

CLI/托管 TUI 默认批次并行上限为 2，应用从启动目录 `config.json` 加载调度配置，CLI 不提供调度参数开关。配置适用于恢复入口，启动时读取一次。逻辑证据：`src/app_config.rs` 的加载/校验测试；`src/main.rs` — `configured_parallel_limits_reach_runtime_and_trace`；`tests/cli_views.rs` — `application_config_is_loaded_before_repository_provider_or_tui_startup`。

工具调度的 `tool_queued` JSON 包含批次位置、能力、批次上限和执行容量；`tool_admitted` 包含批次在途数。它们沿用 Session/Turn/Step 和 call_id 关联，TUI 时间线也显示入队及准入状态，均不添加参数或输出正文。`trace_projection_keeps_success_events_and_scope_without_private_content` 同时校验调度字段和隐私隔离。

JSONL 记录携带 EventSequence、ThreadId、SessionId、TurnId 和可选 StepId；Turn 级事件的 StepId 为 null。

**Evidence**:
- implementation: `src/main.rs` — `trace_json`
- test: `src/main.rs` — `trace_projection_keeps_success_events_and_scope_without_private_content`


### CV-004: CLI exposes only the real provider

正常 `ask`、`trace` 和 `tui` 使用配置中的真实模型服务，按默认profile或`--profile`选择；没有有效选择时明确报错，托管日常入口可进入管理修复。模型来源与协议由[model-services](model-services.md)拥有，确定性 Model 替身只存在于测试支持代码。

**Evidence**:
- implementation: `src/main.rs` — `CliArguments::parse`, `run`
- tests: `src/app_config.rs` — 配置选择校验；`tests/cli_views.rs` — 单来源、默认缺失及managed修复入口


### CV-005: Operator errors expose safe reasons only

`trace` 的 `model_failed` 事件始终包含稳定错误大类；Model 能安全细分时再附加低基数 `reason`。该字段不包含用户问题、工具正文、原始 Provider 响应或诊断字符串；没有可靠原因时省略，而不是输出猜测。

**Evidence**:
- implementation: `src/main.rs` — `trace_json`
- tests: `src/main.rs` — `trace_exposes_a_safe_model_reason_without_the_raw_diagnostic`; `tests/m1_1_minimal_loop.rs` — `agent_classifies_model_failure_and_preserves_diagnostics`


### CV-006: Completed and live views consume the same Trace semantics

`trace` 在 `Agent::run_turn` 返回后读取内存 TraceRecord 并输出 JSONL；`tui` 通过 RunObserver 在 Turn 返回前消费同一 TraceRecord 语义。等待阈值在模型仍运行时进入 TUI；两种投影都不重新生成生命周期事实。

**Evidence**:
- implementation: `src/main.rs` — `run` 的 `trace` 与 `tui` 分支, `project_trace`; `src/agent/mod.rs` — `Agent::trace_records`, `RunObserver`
- tests: `src/main.rs` — `trace_projection_keeps_success_events_and_scope_without_private_content`; `tests/m4_0_live_observation.rs` — `wait_threshold_is_observed_while_the_model_request_is_still_running`


### CV-007: Persistent Thread commands preserve lifecycle boundaries

`thread create` 显式绑定仓库并创建 Thread；`thread show` 不产生运行事实；`ask/trace/tui --resume` 取得独占写权，修复不完整旧 Turn，复验日志中的仓库绑定并创建新 Session。`--repo` 与 `--resume` 互斥，恢复不会接受另一个仓库静默改绑。TUI 在新 Turn Trace 前展示恢复后的模型可见 History 条目数、新 SessionId 和本次实际恢复动作，Conversation 的恢复展示见 [TUI CV-009](tui-conversation.md#cv-009-tui-is-a-sequential-session-projection)，不把旧消息当作新 Session 产生的事实。

**Evidence**:
- implementation: `src/main.rs` — `run`, `run_thread_command`, `CliArguments::parse`
- tests: `tests/cli_views.rs` — `thread_create_show_and_resume_use_the_persisted_binding`; `src/tui.rs` — `recovery_events_are_visible_before_new_turn_events`


### CV-008: Explicit checkpoint commands accept operator-provided summaries

显式 checkpoint 入口为 `thread compact --state <thread.jsonl> --summary-file <summary.md>`，由操作者提供摘要；它取得 store 写权、拒绝空摘要并输出覆盖序号与摘要字节数。`thread show` 随后报告 checkpoint 投影后的 History 条目数，但不会展示摘要正文。同 Turn 自动生成摘要和提交 checkpoint 的行为由 [agent-runtime 的 AR-013](agent-runtime.md#ar-013-inline-automatic-compaction-is-bounded-and-durable)描述，不受此显式命令入口限制。

**Evidence**:
- implementation: `src/main.rs` — `run_thread_command`
- test: `tests/cli_views.rs` — `thread_compact_writes_an_explicit_checkpoint_and_show_projects_the_summary`


## Impact Surface

| Change area | Recheck |
| --- | --- |
| 参数解析与模型装配 | CV-004、CV-007、CV-008；model-services MS-001 |
| 用户输出与安全错误 | CV-001、CV-005 |
| Trace 隔离、字段和时机 | CV-002、CV-003、CV-006；agent-runtime AR-005/007 |
| Thread create/show/resume 与 checkpoint | CV-007、CV-008；durable-thread-recovery DTR-003/008/009/010 |

## Known Consumers

操作者通过 CLI 获取机器可读 Trace、Thread 检查结果和 checkpoint receipt；交互式界面是同一运行时事实的另一个消费者，见 [TUI 能力](tui-conversation.md)。
