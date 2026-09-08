# Codex 授权复用对照

本文件记录授权复用的源码证据、实验差异和后续实践入口；当前进度只看 [STATUS.md](STATUS.md)。

核对日期：2026-09-08。本地 Codex HEAD：`2c9ab84edb3c551b8ae300832631ec7004189efd`。通过 CodeGraph 定位后读取当前文件；核对的核心文件无工作区修改。本次为静态源码与测试断言阅读，未运行 Codex 测试，不代表完整权限链路已验收。

## 两类授权分别保存

| 对象 | Codex 保存与匹配方式 | 实验现状 |
| --- | --- | --- |
| 资源授权 | request_permissions 的答复带 permissions 与 Turn/Session scope，按 environment_id 写入对应状态 | 已支持 Turn/Session；单一虚拟环境，正向读写范围与网络开关 |
| 工具动作批准 | SessionServices.tool_approvals 保存工具生成的缓存键；全部键命中 ApprovedForSession 才跳过询问 | Prompt 命令按完整 Command 与规范化显式资源申请在 Turn/Session 内复用 |

资源授权跨 Turn 有效，不意味着任何命令都免审批；工具动作批准命中也不等于修改默认 Profile。

资源授权入口：[request_permissions handler](../../../codex/codex-rs/core/src/tools/handlers/request_permissions.rs)。先解析环境、规范化路径与权限、拒绝空申请，再向 Session 请求答复。

资源授权归属：[session/mod.rs](../../../codex/codex-rs/core/src/session/mod.rs) 的 `normalize_request_permissions_response`（2968 附近）与 `record_granted_request_permissions_for_turn`（2997 附近）：

- 答复权限与申请权限求交集，不直接信任答复能授予任意范围。实验当前对超出申请的答复返回 InvalidGrant，属于已知差异。
- Turn 授权写入发起申请时的 originating_turn_state；不能因答复迟到就写入新的活动 Turn。
- Session 授权写入 SessionState；两类资源存储均按 environment_id 区分。
- strict_auto_review 与 Session 组合有特殊处理，本次不将其推广为普通用户审批规则。

资源状态：[state/session.rs](../../../codex/codex-rs/core/src/state/session.rs) 的 `record_granted_permissions`（314）按环境合并已有资源授权；[state/turn.rs](../../../codex/codex-rs/core/src/state/turn.rs) 有对应的轮内存储。

资源使用：[handlers/mod.rs](../../../codex/codex-rs/core/src/tools/handlers/mod.rs) 的 `apply_granted_turn_permissions`（256）实际同时读取 Session 与 Turn 授权。它合并申请和已有授权、检查是否可视为已批准，并在命中时使用存储的授权范围，保留其中的拒绝路径。RequireEscalated 有提前返回分支，不能认为一切执行方式都沿用同一合成逻辑。

## 工具批准不是统一的命令字符串缓存

[sandboxing.rs](../../../codex/codex-rs/core/src/tools/sandboxing.rs) 的 `with_cached_approval`（70）：空键仍询问；非空键必须全部命中 ApprovedForSession；只有 ApprovedForSession 才逐键存入缓存。新 SessionServices 创建空 ApprovalStore，见 [session/session.rs](../../../codex/codex-rs/core/src/session/session.rs) 1411 附近。这里的内存缓存不能直接解释为关闭进程后仍会恢复的持久规则。

[approvals.rs](../../../codex/codex-rs/core/src/tools/approvals.rs) 的 `cache_keys`（233）分别构造：

- ExecCommand：environment_id、可执行项、规范化命令、cwd、tty、sandbox_permissions、additional_permissions；结构见 [UnifiedExecApprovalKey](../../../codex/codex-rs/core/src/tools/runtimes/unified_exec.rs)（91）。改变执行上下文或申请权限可能改变缓存键。
- ApplyPatch：每个文件一个环境与路径键；因此可以复用已批准文件的子集。
- RequestPermissions 等分支不使用这里的通用动作缓存，资源授权走前述独立状态。

实验现有完整虚拟命令键不等同于上述 ExecCommand 键。后续实现动作 Session 缓存前，应单独决定教学模型的匹配字段，避免把现有 Turn 容器简单改成 Session 容器。

## 已阅读的测试证据

| 测试位置与符号 | 实际检查的内容 |
| --- | --- |
| [request_permissions.rs](../../../codex/codex-rs/core/tests/suite/request_permissions.rs):1809 `request_permissions_grants_do_not_carry_across_turns` | Turn 授权后进入下一轮，缺少本次 additional_permissions 的特定调用收到缺参错误；不是直接断言 OS 写入被拒绝 |
| 同文件:1925 `request_permissions_session_grants_carry_across_turns` | Session 资源授权后下一轮写入成功；测试允许中途出现 ExecApprovalRequest，不能据此宣称所有命令免审批 |
| [session/tests.rs](../../../codex/codex-rs/core/src/session/tests.rs):7021 `record_granted_request_permissions_for_turn_uses_originating_turn` | 替换活动 Turn 后，批准仍写回原 Turn，新 Turn 没有得到授权 |
| 同文件:7072 `request_permission_grants_are_environment_keyed` | remote 的 Turn/Session 授权不能从 local 取到 |
| [permission_preapproval_tests.rs](../../../codex/codex-rs/core/src/tools/handlers/permission_preapproval_tests.rs):24、46 | 重排且未扩权的申请可复用；申请已拒绝子路径的读写不能直接视为已批准 |
| [approvals.rs](../../../codex/codex-rs/core/tests/suite/approvals.rs):2205 `approving_apply_patch_for_session_skips_future_prompts_for_same_file` | 下一轮修改同一文件不再提示；测试使用 DangerFullAccess，证明审批缓存行为，不能替代受限沙箱证据 |

尚未完成命令缓存全字段变更矩阵、恢复会话/持久化行为、全部正常/审批/沙箱拒绝路径的完整测试对照。以上测试只进行了静态阅读。

## 下一实现切片草案：Session 资源授权

后续学习者已表达资源跨轮复用、范围限制及新运行态 Session 失效，完成 Session/Thread 答疑后要求继续。以下 Session 资源设计已实现，证据见 EXPERIMENTS；动作批准 Session 缓存仍待后续切片。

目标：验证资源授权可跨 Turn 复用且不会跨新的模拟 Session 泄漏。当前保持现有 Prompt 命令批准的 Turn 匹配语义，随后单独研究动作缓存。

- SessionContext 持有 Session 资源授权；TurnContext 继续持有 Turn 资源授权与命令批准。
- 本次有效资源权限为默认 Profile、Session 授权和当前 Turn 授权的合成结果。任何授权均不能覆盖 Forbidden。
- 审批答复需要表达资源的 Turn/Session 时效；命令批准时效与资源时效分开，不能用一个 ApproveSession 同时偷偷延长两者。
- Turn 结束只清除轮内授权；新的 ScenarioRunner.run 创建空 Session 授权。文件状态与授权分别传递：用上一轮实验的 final_files 初始化新实验，验证文件保留但授权失效。
- trace 区分授权的保存范围与复用来源，包含 Session 结束的失效记录。

验收对照：跨 Turn 使用同一资源；换命令仍可使用资源但 Prompt 独立审批；扩大目录范围不能复用；Turn 与 Session 混合授权在换轮后分别失效/保留；新 Session 保留文件却无旧授权；已有资源授权时 Forbidden 仍无 Attempt。

源码对照产生的后续实践项：动作批准 Session 缓存及匹配字段、持久规则保存与重载、环境隔离、异步迟到答复、拒绝路径与权限求交集、内部 Attempt 重试。它们分别建立切片，不将未模拟的能力描述为已支持。

## 命令批准 Session 缓存：已实现语义

用户要求加快动作并继续遵循 WORKFLOW。复用已确认的资源/命令独立判定、运行态生命周期和 Forbidden 优先级；不重复复核这些设计。

建议教学匹配键为完整 Command（cwd 与全部操作）加规范化后的显式 requested Profile。命令批准和资源授权分别选择 Turn/Session 时效。CallId、原因文字与故障注入不属于命令权限键；单一虚拟环境中不添加尚未模拟的环境、TTY 或执行方式字段。资源列表排序去重后比较，避免纯顺序差异导致重批。Turn 与 Session 命令缓存采用同一匹配定义，避免轮内规则比跨轮规则更宽松。

这里有一项需要学习者表达的新增控制语义：命令与 cwd 不变，但显式资源申请改变（包括从有申请改为空申请），即使资源已经覆盖，是否仍视为不同的动作审批请求？建议视为不同；Codex ExecCommand 的缓存键包含 additional_permissions，本实验拟保持这种保守的上下文匹配边界。具体协议与资源合成顺序仍不宣称是 Codex 原样实现。

轻量审查与准备的验收矩阵：

- 正常：T1 批准 Session 命令，T2 同键跳过命令审批；资源权限照常单独检查。
- 失败：缓存未命中时仍走 ApprovalPolicy/Reviewer；拒绝或 Never 不产生 Attempt。
- 边界：cwd、操作内容、申请范围变化应依确定的匹配语义重新检查；新 Session 不复用；Forbidden 始终先拒绝。
- 两种混合时效：Session 命令加 Turn 资源，在 T2 仍可能因资源不足失败/申请；Turn 命令加 Session 资源，在 T2 仍需命令审批。
- trace 显示命令命中来源（策略、Turn、Session、未命中）、缓存键与失效范围。

学习者已表达申请变化需再申请，并在确认批准后命令/资源分别存储、执行时合成后要求实现。上述方案已落实，38 项测试与七个场景证据见 EXPERIMENTS。先前待表达的说明保留为设计依据；当前无待确认的匹配语义。新 `Approve` 答复分开指定两类时效，旧答复保留兼容语义；资源申请排序去重同时用于缓存及剧本匹配。
