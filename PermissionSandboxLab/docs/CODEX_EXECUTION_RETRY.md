# 执行方式与工具内部重试：源码对照

2026-09-11 补充：跨应用目的、默认配置、版本纠正与实验验证提案见 [内部重试架构研究](RETRY_ARCHITECTURE_RESEARCH.md)。本地版本 on-failure 已是 OnRequest 别名；本文下方“调用方局部恢复”比较只描述该恢复路径，当前实验也已实现自有契约的受限资源扩展内部重试，当前状态以 STATUS 为准。

核对日期：2026-09-09；本地 Codex HEAD `2c9ab84edb3c551b8ae300832631ec7004189efd`。先使用 CodeGraph 定位，再针对未返回的源码范围读取实现与测试。本文是该版本的静态证据，不表示运行过 Codex 测试；实验实际行为仍见 DESIGN，推进状态只看 STATUS。

## 首次尝试怎样选择执行方式

[orchestrator.rs:173](../../../codex/codex-rs/core/src/tools/orchestrator.rs) 处理审批要求：Forbidden 直接返回；NeedsApproval 等待审批；Skip 在 strict_auto_review 下仍会要求审查。不能把 Skip 一律解释为没有审查。

同文件 232–303 行在审批后计算首次执行方式。选择综合考虑请求的 sandbox_permissions、审批要求中的 bypass_sandbox、文件系统约束、owner network policy、工具偏好与执行设施。默认 Profile 不因选择某次执行方式而被永久改写。

两个容易混淆的结论：

- 总体命令判定允许，不意味着每段都被显式规则允许。后者才可能产生规则驱动的 bypass_sandbox。
- SandboxType::None 不足以证明没有沙箱。执行器负责隔离时，本机可以没有包装器，sandbox_requested 仍为 true。

[sandboxing_tests.rs:120](../../../codex/codex-rs/core/src/tools/sandboxing_tests.rs) 验证附加权限请求与显式策略 bypass 可以共同影响首次尝试；135 行验证显式提权；150 行验证 deny-read 同时阻止显式提权与规则 bypass。

[exec_policy_tests.rs:1884](../../../codex/codex-rs/core/src/exec_policy_tests.rs) 验证仅部分命令段显式 Allow 时 bypass 为 false，即使总体仍为 Skip；1915 行验证每段显式 Allow 时 bypass 为 true。owner network policy 的额外限制见 orchestrator.rs:150、233，本次未找到并核对其对应测试。

## 内部重试的实际门槛

[orchestrator.rs:317](../../../codex/codex-rs/core/src/tools/orchestrator.rs) 只将结构化 SandboxErr::Denied 送入此分支，其余错误直接返回。接下来依次检查：

1. 网络拒绝是否具有可处理的审批上下文。
2. 工具是否允许失败后升级。
3. 当前审批制度与工具是否允许发起无沙箱审批；存在有条件的网络特例。
4. 文件系统及 owner network 约束是否允许该执行变化。
5. 是否需要重新审批；strict_auto_review 要求新的审查，其他路径可能复用先前批准。

获准后创建 retry_attempt，使用同一个 req 和 tool_ctx 再调用 run_attempt（462–484 行），然后直接返回第二次结果。这段编排至多两次尝试，没有递归重试。它未做通用的产物完整性核验、幂等性检查或剩余操作截取；具体工具是否有额外保护需另行核对。

工具差异必须保留：[sandboxing.rs:330](../../../codex/codex-rs/core/src/tools/sandboxing.rs) 默认在 OnRequest/Never 下不发起普通无沙箱重试审批，UnlessTrusted 允许，Granular 由配置决定。UnifiedExecRuntime 使用该默认方法；[apply_patch.rs:134](../../../codex/codex-rs/core/src/tools/runtimes/apply_patch.rs) 覆盖方法并允许 OnRequest。不能把一个工具的行为推广成全部工具的默认行为。

[guardian_tests.rs:879](../../../codex/codex-rs/core/src/session/tests/guardian_tests.rs) 的 sandbox_denied_retry_uses_the_action_policy_and_reviewer 使用首次拒绝的 Fake runtime，核对审批沿用动作的 CallId/TurnId、包含重试原因，并断言批准后尝试数为 2。该测试证明编排与审批归属，不证明真实进程隔离或重复副作用安全。

## 与当前实验的区别

| 维度 | 当前调用方局部恢复 | 此 Codex 内部重试路径 |
| --- | --- | --- |
| 首次结果 | 已返回调用方 | 编排内部处理，尚未返回最终结果 |
| 身份 | 新 Call，关联 recovery_of | 同一 Call，上下文不变，新尝试 |
| 重跑内容 | 核验后截取剩余操作 | 再次传入原请求 |
| 副作用保护 | 显式完整性/缺失检查，不重复前序操作 | 本层未提供通用幂等性保护 |
| 执行变化 | 明确申请并合成资源，继续受限执行 | 条件允许时改变沙箱选择；网络分支可能保留沙箱 |

因此“日志追加 → 写报告 → 越界复制”若整条再执行，日志可能重复。这是源码行为对实验设计的反例推导，并非本次运行得到的真实证据。

## 已结束的切片建议（仅追溯）

状态 closed：下述建议属于内部重试实现前的讨论，后续已选择保留受限执行并完成验证。模拟绕过未被纳入当前范围；本节不安排任务，实际机制看 DESIGN，下一动作看 STATUS。保留用于解释设计演变。

先定义每次 Attempt 的执行方式、选择依据及不可绕过约束，再接内部第二次 Attempt。保持现有默认行为；新增模式只作用于当前尝试，不改写 Profile 或临时授权。任何无沙箱对照仍限于内存模拟。

执行方式至少需要区分默认受限、附加已批资源后受限，以及显式启用的模拟绕过；同时表达何种约束阻止绕过。需要学习者先表达这些模式的选择规则，再实现。默认 Allow 与每个操作显式 Allow 的来源需要保留，不能只凭最终 Allow 枚举推断模式。

2026-09-11 实验已增加显式配置的内部资源审批重试，保留沙箱并限制无已完成副作用的原命令重跑，最多两个 Attempt；实际行为见 DESIGN。它与本页所述 Codex 无沙箱升级分支有意区分。模拟绕过及规则驱动执行方式仍未实现，不把现有 OnRequest/Never 解释为普遍自动重试。

2026-09-11 补充核对了下节的进程创建、输出分类及审批主链。仍未覆盖全部平台后端内部实现、网络审批完整路径和各门槛的完整测试矩阵；真实分类准确性未运行验证。这些不由单个 Fake 编排测试替代。

## 2026-09-11 主链补核：正常执行、审批与沙箱拒绝

本节关闭原 M2_CLOSEOUT/STATUS 中这三条主链的静态源码与对应测试定位缺口。范围为 `exec_command` 的 UnifiedExec Direct 主链，包含本地 Windows 启动分派及执行器返回拒绝的接入点；不声称覆盖所有工具、全部远程协议或所有后端系统调用。源码仍为 `D:\Program\codex` 的 HEAD `2c9ab84edb3c551b8ae300832631ec7004189efd`，工作区干净。本轮先用 CodeGraph 定位 `UnifiedExecRuntime`、`open_session_with_sandbox`、`check_for_sandbox_denial_with_text`，再读取缺失范围与测试。未修改 Codex 源码、未编译、未运行上游测试或本机真实沙箱，也未重新核验已安装 CLI。

### 从工具入口到执行结果

1. [ExecCommandHandler::handle_call](../../../codex/codex-rs/core/src/tools/handlers/unified_exec/exec_command.rs)（139、392–422 行）解析参数、构造 ExecCommandRequest，再进入进程管理器；常规模式调用 exec_command，一次性模式调用 exec_command_to_completion。
2. [process_manager.rs](../../../codex/codex-rs/core/src/unified_exec/process_manager.rs) 的 exec_command_inner（481 行）先调用 open_session_with_sandbox（1337 行）。后者准备环境，计算执行审批要求，构造 UnifiedExecRequest/ToolCtx，进入 ToolOrchestrator::run。
3. [executable_identity.rs](../../../codex/codex-rs/core/src/exec_policy/executable_identity.rs)（18 行）处理 Shell 可执行文件身份及命令分段；[exec_policy.rs](../../../codex/codex-rs/core/src/exec_policy.rs)（324–445 行）将规则综合结果映射为 Forbidden、NeedsApproval 或 Skip。Prompt 被审批制度禁止时也转为 Forbidden；只有各命令段都显式 Allow 才设置 bypass_sandbox。
4. [orchestrator.rs](../../../codex/codex-rs/core/src/tools/orchestrator.rs)（173–307 行）在执行前处理审批，再选择当次沙箱并调用 runtime。Forbidden 直接拒绝；Skip 在 strict_auto_review 下仍请求审查。批准不是对硬性禁令的覆盖，也不是永久改写默认权限。
5. [UnifiedExecRuntime::run](../../../codex/codex-rs/core/src/tools/runtimes/unified_exec.rs)（255、509–545 行）准备命令及权限，调用 open_session_with_exec_env。进程管理器（1171–1334 行）通过 attempt.env_for/env_for_exec_server 准备执行请求，再使用本地 spawn_process 或执行器 backend.start 启动。
6. [spawn.rs](../../../codex/codex-rs/sandboxing/src/spawn.rs)（45–101 行）把 WindowsRestrictedToken 请求连同 PermissionProfile、workspace_roots、后端等级及覆盖项传入 [Windows 会话启动入口](../../../codex/codex-rs/windows-sandbox-rs/src/unified_exec/mod.rs)（50 行）。该入口按等级选 Elevated 或 legacy；legacy 不支持 managed proxy 时直接报错。这是静态分派事实，不是本机后端就绪证据。
7. 启动得到 UnifiedExecProcess 后，exec_command_inner 收集输出、维护存活进程及退出状态，最后返回 ExecCommandToolOutput（process_manager.rs:777）。已结束的普通命令可以携带非零 exit_code；仍存活的命令返回 process_id 供 write_stdin 使用。工具 Rust Result 的 Ok 不等于命令退出码为零。

### 审批请求与答复怎样闭环

[UnifiedExecRuntime::approval_action](../../../codex/codex-rs/core/src/tools/runtimes/unified_exec.rs)（168 行）把命令、环境、cwd、权限、tty 和理由等送入 ApprovalAction::ExecCommand。

[Session::request_approval](../../../codex/codex-rs/core/src/tools/approvals.rs)（495–599 行）先检查 permission-request hooks，没有 hook 决定时按捕获的审批上下文路由到 Guardian 或用户；strict_auto_review 强制 Guardian。into_tool_result（463 行）将 Denied/TimedOut 变成 ToolError::Rejected，Abort 变成 TurnAborted；批准才返回编排器继续执行。

用户审批路径（approvals.rs:696–757）先尝试会话缓存，未命中则调用 [request_command_approval](../../../codex/codex-rs/core/src/session/mod.rs)（2532 行）：先登记 oneshot 答复通道，再发 ExecApprovalRequest，随后等待答复；通道丢失按 Abort 处理。[exec_approval](../../../codex/codex-rs/core/src/session/handlers.rs)（176 行）处理答复，普通决定经 notify_approval 唤醒等待者，Abort 中断任务。

补核当前缓存字段：environment_id、executable、规范化 command、cwd、tty、sandbox_permissions、additional_permissions（approvals.rs:233），用户路径还组合环境策略 fingerprint（725–738 行）。[with_cached_approval](../../../codex/codex-rs/core/src/tools/sandboxing.rs)（70 行）仅在全部键命中 ApprovedForSession 时复用，也只保存这种决定。这里核对了字段集合，未声称每个字段变化都有已运行的测试。

### 错误分类矩阵与拒绝时机

| 实际阶段/条件 | 内部表示与返回路径 | 能得出的结论 |
| --- | --- | --- |
| 策略 Forbidden 或审批拒绝 | 编排器返回 ToolError::Rejected；open_session_with_sandbox 的通用映射将其包装为 UnifiedExecError::CreateProcess；handler 返回 RespondToModel | 此主链尚未启动该命令；CreateProcess 名称不能单独证明 OS 创建进程失败 |
| 本地 spawn 或执行器 start 失败 | open_session_with_prepared_exec_env 返回 CreateProcess，沿上述错误链返回 | 要用原始原因区分路径、启动设施与策略问题，不能算作命令运行中的资源拒绝 |
| 普通命令非零退出，未被识别为沙箱拒绝 | 收集退出码后返回 Ok(ExecCommandToolOutput) | 非零退出不必然产生 ProcessFailed，也不进入编排的沙箱拒绝重试分支 |
| 进程管理/控制失败 | failure_message、终止失败等可返回 ProcessFailed | 不是“所有普通非零退出”的统一类别；网络拒绝监控也可能走此失败路径 |
| runtime 启动期间已识别沙箱拒绝 | UnifiedExecError::SandboxDenied → ToolError::Codex(SandboxErr::Denied) → orchestrator | 才有机会进入已记录的有条件第二次尝试 |
| runtime 已返回进程，收集输出时才识别拒绝 | exec_command_inner 或 write_stdin 直接返回 SandboxDenied | 已离开这次 orchestrator.run，不会从该位置再进入其内部重试分支 |
| handler 收到终态 SandboxDenied | handler:423–450 将原输出、退出码包装成工具输出，process_id=None | 模型侧可见形态并非总有独立的 SandboxDenied 标签；必须保留内部阶段与输出来源 |

依据：[process.rs](../../../codex/codex-rs/core/src/unified_exec/process.rs)（288–430 行）、process_manager.rs（637–796、1171–1442 行）和 exec_command handler（421–455 行）。from_spawned 在早退出检查及 150 ms 宽限期内检查拒绝；晚些退出由管理器再检查。因此“检测发生在哪一层”影响是否能进入编排重试，而不是所有拒绝都经过相同重试路线。此时机差异是源码推导，本轮没有运行时序对照，也未定位到直接断言该差异的专项测试。

[denial.rs](../../../codex/codex-rs/sandboxing/src/denial.rs)（13–73 行）的启发式先排除 SandboxType::None 和退出码 0，再检查输出中的七种英文关键词，之后才排除 2/126/127，另有 Unix LinuxSeccomp 的 SIGSYS 退出码判断。故 127 配合 `permission denied` 仍可能被识别为拒绝；不能把 quick-reject 理解为最高优先级。显式 executor_reported_denial 可独立触发拒绝（process.rs:307–334），即便本地 sandbox_type 为 None。

这不是对真实系统调用结果的完美分类：非沙箱错误也可能含关键词；本地化报错或命令吞掉失败并返回 0 也可能不被启发式识别。误报/漏报是从谓词推导出的边界，不是本轮测得的准确率。作为旁证，[exec.rs::finalize_exec_result](../../../codex/codex-rs/core/src/exec.rs)（745–799 行）也把非拒绝、非超时的普通输出返回 Ok；但这不是 UnifiedExec 主链，不能用它替代上述逐层核对。

### 对应测试：已读断言，未执行

| 对应行为 | 测试与已核对的断言 | 证据限制 |
| --- | --- | --- |
| 正常工具输出 | [unified_exec.rs:1786](../../../codex/codex-rs/core/tests/suite/unified_exec.rs)，exec_command_reports_chunk_and_exit_metadata：退出码 0、无存活 process_id、chunk 与截断元数据 | 使用 mock 模型响应；跳过 Windows 目标、受限环境和无网络环境 |
| 非零退出保留 | [mod_tests.rs:759](../../../codex/codex-rs/core/src/unified_exec/mod_tests.rs)，completed_pipe_commands_preserve_exit_code：运行 bash exit 17 后 process.exit_code()==Some(17) | 验证进程层，不独自证明完整 handler 输出 |
| 审批允许、拒绝与无需审批 | [approvals.rs:1710–1803](../../../codex/codex-rs/core/tests/suite/approvals.rs)，approval_matrix_covers_group 的 UnifiedExec 组；run_scenario:2022–2201 发送 mock 工具调用、等待审批、提交答复并验证返回内容 | 允许案例验证命令输出；拒绝案例验证 rejected by user；未把“拒绝提示”夸大为文件副作用断言 |
| 沙箱允许执行 | [unified_exec.rs:3456](../../../codex/codex-rs/core/tests/suite/unified_exec.rs)，unified_exec_runs_under_sandbox：read-only/Never 下输出 hello | 明确跳过 Windows 宿主；不能证明 Windows 就绪 |
| 真实沙箱拒读主链测试定义 | 同文件:3538，unified_exec_enforces_glob_deny_read_policy：非零退出、允许内容存在、秘密内容不泄漏且包含拒绝信息 | cfg(unix)，mock 模型响应；不是本机执行证据 |
| 检测谓词 | [exec_tests.rs:31–99](../../../codex/codex-rs/core/src/exec_tests.rs)：无关键词、关键词、127 command not found、None 模式、聚合输出及零退出等 | 构造输出的静态单元测试；未验证真实平台分类准确率 |
| 拒绝后审批与第二次尝试 | [guardian_tests.rs:879](../../../codex/codex-rs/core/src/session/tests/guardian_tests.rs)，sandbox_denied_retry_uses_the_action_policy_and_reviewer：审批 CallId/TurnId、retry reason、尝试数 2 | DeniedOnceRuntime 是 Fake；不证明 OS 拒绝或重复副作用安全 |
| 管理失败区别于退出码 | [process_tests.rs:168](../../../codex/codex-rs/core/src/unified_exec/process_tests.rs)，remote_terminate_confirmed_updates_state_on_success_only：终止失败是 ProcessFailed，进程未被标记退出 | 假远程进程控制对象 |
| 缓存环境隔离 | [runtimes/unified_exec.rs:621](../../../codex/codex-rs/core/src/tools/runtimes/unified_exec.rs)，approval_key_includes_environment_id：改变环境使键不同 | 不替代所有字段变化矩阵 |
| Windows 底层权限测试定义 | [windows unified_exec/tests.rs:679](../../../codex/codex-rs/windows-sandbox-rs/src/unified_exec/tests.rs)，legacy_workspace_write_delete_is_limited_to_writable_roots：workspace/TEMP/TMP 目标删除，outside 内容和受保护 .git 保留，命令最终退出 0 | 仅静态阅读，未运行删除；测试本身说明退出 0 也可伴随某步访问被拦截，不是 M3 写入场景验收 |

### 补核结论与保留缺口

正常、审批和拒绝的主链静态对照已补齐；此前“只读了错误枚举”的局限已消除。没有修改 PermissionSandboxLab 的重试契约：已有副作用或结果未知仍直接交还调用者。

仍独立保留：上游测试实际运行、已安装 CLI 与源码版本对应关系、真实 Windows 有效权限和可用性、真实错误分类准确性、缓存全部字段变化测试、拒绝检测时机专项验证，以及全平台/全工具/完整网络审批矩阵。本节不安排这些支线，也不代表 M3 已开始或完成；下一动作只看 STATUS。
