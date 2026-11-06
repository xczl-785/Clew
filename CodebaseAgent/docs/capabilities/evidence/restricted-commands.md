# 受限命令与权限实现及回归定位

本页对应[能力正文](../restricted-commands.md)，只定位当前实现和具名测试；列出或阅读测试不表示本轮执行。稳定规则归[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)，交付与验收归[STATUS](../../STATUS.md)及其历史入口。

## 命令准入与资源申请

实现：`src/tools/command_policy.rs::assess`分析实际平台命令，`src/tools/approval.rs::resources`和`ToolRegistry::authorize_call`组合资源请求与命令准入。`src/approvals.rs::AdmissionDecision`区分Allow/NeedsApproval/Forbidden，`ApprovalSession::authorize`在同一策略锁内核对准备版本并优先拒绝Forbidden。

`tests/command_policy_admission.rs`的`ordinary_registry_call_in_ask_and_auto_skips_approval_and_keeps_restricted_baseline`、`ordinary_registry_call_with_network_metadata_still_requires_exact_action_approval`、`dangerous_registry_call_uses_user_in_ask_and_reviewer_in_auto`及`full_dangerous_registry_call_is_forbidden_before_worker_admission`定位普通沙箱直跑、显式资源审批、危险人工/模型分流和禁止不进入请求/Worker的链路。危险样例使用Spy执行端，不能作为实际运行危险命令的授权。

资源与平台边界另见`tools::approval::tests`、`tests/permission_boundaries.rs`、`tests/approval_admission.rs`；原生后端和回收测试入口归能力正文，不把Windows结果推广至macOS。

## 批准与最终启动

实现：`src/approvals.rs`拥有Session隔离缓存、策略版本和一次性Authorization；`src/tools/execution.rs`在实际Worker入口消费授权。`approvals::tests`定位切档、过期/取消、Forbidden优先级与Session缓存；`tests/approval_admission.rs`定位实际Worker准入和取消；`approvals::model_reviewer::tests`定位独立只读审查及失败分类。receipt的持久/恢复定位`thread_store::approval_tests`，不表示旧批准可重放。

## 模式归属与新建初值

实现：`ThreadPermissionStore`保存Thread自身模式，`TuiPreferences`与`TuiState`共享进程临时默认，`SessionFactory`装配根/子会话。规则分别归[权限来源](../../contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)与[Thread元数据](../../contracts/PERSISTENCE_CONTRACT.md#thread权限模式)。

`src/tui/permission_approval.rs::tests`中的`conversation_mode_is_saved_without_changing_global_default`、`conversation_permission_save_failure_keeps_mode_and_policy_version`、`runtime_permission_choice_survives_submission_failure_new_and_deleted_conversations`及`blank_choice_does_not_write_or_conflict_with_global_configuration`定位持久保存、失败原子性、空白页/进程默认及全局配置边界。

## 审批呈现与执行来源

`Action::permission_scope`和`command_policy_reason`由`src/tools/approval.rs::ToolRegistry::authorize_call`在同一次资源/风险计算后附加，不替代准入或执行授权。上述网络和危险命令集成测试同时核对这些宿主呈现事实与完整原参数。

摘要/详情、空行/滚动、危险+扩权、Auto非模态和结构化receipt标签的具名测试统一见[TUI权限证据](tui-conversation.md#权限选择与审批呈现)，不在本页复制界面规则。
