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

实验现有完整虚拟命令键不等同于上述 ExecCommand 键。当前已按用户确认的完整 Command 加规范化 requested 实现独立 Turn/Session 命令缓存；具体匹配与生命周期见 [DESIGN](DESIGN.md)。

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

## 实验现状与未模拟差异

资源授权、命令批准均已支持独立 Turn/Session 时效；申请变化即改变命令审批键，即使已有资源足够也不复用旧键。Session 结束清除临时授权；持久规则另走文件保存与重载。实现语义见 [DESIGN](DESIGN.md)，验证见 [EXPERIMENTS](EXPERIMENTS.md)。

环境隔离、异步迟到答复及权限求交集仍未模拟。当前已增加独立硬性资源禁令与自有契约的内部 Attempt 重试，但不等于完整复刻 Codex 的拒绝路径或重试策略；见 [M2 收尾](M2_CLOSEOUT.md)。持久规则差异见 [CODEX_PERSISTENT_RULES](CODEX_PERSISTENT_RULES.md)。已结束的设计表达与验收准备保留在 [历史入口](history/README.md)。
