# Codex权限默认值与会话选择核对

历史说明：固定版本调查/候选记录，不是CBA当前规则或实施授权。CBA后续已交付的差异与取舍见[历史包](README.md)及[收口记录](../closed/2026-11-06-permission-approval-ui.md)；现行语义由[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)拥有。

本次为用户质疑CBA“切当前同时保存默认”后的只读调查。参考本地Codex干净版本`013972416711fafcc05fee618d42d22d1a4e3c7c`，未构建／调用真实模型；跨仓路径依赖两仓同处`D:\Program`布局，仅作证据。当前修复／待决状态归[STATUS](../../STATUS.md)，本页不授权修改默认值语义。

本文保留`0e1e7bd`阶段的调查与实施边界；后续`39f0ffc`已按用户决定分离CBA会话模式与全局初值，当前行为见[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)，其后的进程临时默认现行语义见[权限来源与范围](../../contracts/PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)。Codex的主动／恢复来源、已加载切换与冷恢复优先级现已补充[定向核对](2026-11-06-permission-runtime-precedence.md)，不能把下文的初步分层当成统一覆盖公式。

## 三类状态不能合并

| 范围 | Codex固定版本事实 | 证据 |
| --- | --- | --- |
| 用户级全局默认 | `config.toml`的`approval_policy`、`approvals_reviewer`、`default_permissions`或legacy `sandbox_mode`；用户可编辑文件或显式调用配置写API | [字段定义](../../../../../codex/codex-rs/config/src/config_toml.rs) L193／236；[用户配置API](../../../../../codex/codex-rs/app-server-protocol/src/protocol/v2/config.rs) L1107 |
| 正常已连接会话选择 | `/permissions`发带thread_id的`thread/settings/update`，不顺带写用户配置；Full Access确认文案明确只对session应用 | [线程更新](../../../../../codex/codex-rs/tui/src/app/config_persistence.rs) L268–363；[确认](../../../../../codex/codex-rs/tui/src/chatwidget/permission_popups.rs) L494–498 |
| 同一TUI运行中的新任务 | 新建时先读取配置，再叠加explicit runtime overrides；因此不能说选择绝对只影响一个Thread | [新会话装配](../../../../../codex/codex-rs/tui/src/app/new_session.rs) L63–108；[回归](../../../../../codex/codex-rs/tui/src/app/tests/background_task_defaults_tests.rs) L630–682 |
| 已有Thread恢复 | Thread独立保存设置，未显式覆盖时恢复其设置；这不是从普通聊天正文恢复批准缓存 | [Thread设置](../../../../../codex/codex-rs/core/src/session/thread_settings.rs) L19；[恢复权限](../../../../../codex/codex-rs/tui/src/resume_permissions.rs)；[恢复回归](../../../../../codex/codex-rs/app-server/tests/suite/v2/thread_resume.rs) L1111 |

`-a/-s/--approve-for-me/--yolo/-c/-p`属于启动覆盖／配置档选择，不能将参数生效解释成保存全局默认。见[CLI](../../../../../codex/codex-rs/tui/src/cli.rs)及[覆盖处理](../../../../../codex/codex-rs/utils/cli/src/config_override.rs)。

## 例外与空白页

Codex启动页会异步创建Thread；连接前直接选择profile会提示等待连接，不能据此把“没有Thread”自动定义成编辑全局默认。见[startup](../../../../../codex/codex-rs/tui/src/app/startup.rs) L530和[profile选择](../../../../../codex/codex-rs/tui/src/app/config_persistence.rs) L278。

legacy／pre-thread预设动作会触发`UpdateApprovalsReviewer`，处理器可能只持久写reviewer字段；显式开启GuardianApproval实验也会批量保存审批／权限字段。这些有独立操作语义，不证明正常`/permissions`普遍保存全局默认。见[legacy预设](../../../../../codex/codex-rs/tui/src/chatwidget/permission_popups.rs) L268、[事件持久处理](../../../../../codex/codex-rs/tui/src/app/event_dispatch.rs) L2775–2801、[实验设置](../../../../../codex/codex-rs/tui/src/app/config_persistence.rs) L727–805。

## CBA实际差异与本轮边界

在`0e1e7bd`阶段，CBA的`handle_permission_key`先更新broker，再由`service_permission_save`调用配置owner保存`permissions.mode`。这是当时的本地实现语义，不能称为Codex正常picker的对应行为；当时CBA也没有实现Thread独立权限设置恢复。之前将其简化成“当前／默认两级”的说明不够准确。

本轮用户要求先修空白对话入口并推送替换，已有会话的自动默认保存暂不改变。空白页不创建假broker：使用宿主配置和可用模型形成初始选择；首条消息创建真实Session时应用该选择。默认保存失败仍保留初始选择，并明确提示；不声称一个尚不存在的Session已经切换。

后续对齐应分开“当前／本次运行选择”和“显式保存新会话默认”，再单独确定Thread恢复设置；恢复模式与恢复具体动作授权、批准缓存仍须区分。当前尚未实施这项全局／会话语义调整，不将本轮空白页修复表述成已全面对齐该部分。
