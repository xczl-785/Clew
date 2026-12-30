# 权限与命令策略历史包

本目录保存2026-11-06权限机制、命令策略和界面改造的原计划、固定版本调查与交付证据，traceback-only。已实现知识已进入现行契约/指南/能力页；本目录不再安排实施，也不把早期缺口、五条白名单或旧Auto弹窗作为当前行为。

现行入口：[权限执行契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)、[界面契约](../../contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)、[操作指南](../../guides/permission-approval.md)、[命令能力](../../../capabilities/restricted-commands.md)、[TUI能力](../../../capabilities/tui-conversation.md)。体验验收与保留边界见[收口记录](../closed/2026-11-06-permission-approval-ui.md)，当前工作只看[STATUS](../../STATUS.md)，后续候选见[Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#三级权限审批的范围外增强)。

| 材料 | 保留用途 |
| --- | --- |
| [三级权限原计划](permission-approval-plan.md) | P0–P5职责、竞争反例和学习复核要求；早期最小命令策略/默认保存已被后续决定替代 |
| [命令策略原计划](command-execution-policy-plan.md) | 普通沙箱直跑、三态准入与Codex做/不做取舍；阶段表不再是待办 |
| [权限界面原计划](permission-ui-plan.md) | 三项实施顺序及摘要反馈；现行交互归界面契约 |
| [默认值初次调查](2026-11-06-permission-defaults.md) | 0e1e7bd阶段的原差异，不覆盖后续Thread/进程临时默认决定 |
| [Codex运行时优先级](2026-11-06-permission-runtime-precedence.md) | 固定版本主动/恢复、已加载/冷恢复差别；CBA保留自己的简化语义 |
| [命令规则比较与候选](2026-11-06-command-allow-rules.md) | CBA/Codex/DeepSeek Harness/OpenCode对照及未采纳清单，不是现行白名单 |
| [权限与默认值交付](2026-11-06-permission-approval-delivery.md) | 空白页修复、Thread持久化、临时默认及原生执行证据 |
| [命令策略交付](2026-11-06-command-execution-policy-delivery.md) | P1–P4测试、策略拒绝/缓存/版本门禁及原生资源验证 |
| [界面及反馈交付](2026-11-06-permission-ui-delivery.md) | d9874ca、fcb9a42、951690c分项交付、摘要/空行修正与安装指纹 |
| [旧H5](ui-prototype/index.html) / [源片段](ui-prototype/permission-preview.html) | 方案讨论原样；Auto/策略拒绝弹层已弃用，不是当前产品规格 |

实际生产绘制与复现脚本保留在[界面样例](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/assets/permission-design/README.md)，因为生产TestBackend导出入口仍写入该目录。旧H5独立归档，不等同真实终端截图。源码链接用于追溯，历史行号与实施前判断不代表当前分支。
