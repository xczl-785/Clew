# 权限执行与审批界面收口

2026-11-06用户在`951690c`摘要/滚动提示/空行修订后明确回复“通过”，要求整理文档。本页保存产品体验验收与交付边界，traceback-only；当前动作见[STATUS](../../STATUS.md)。产品体验通过不等于原P5所有教学复核、reviewer质量评测或Mac验证已完成。

## 验收范围与证据

- 命令策略在此前已由用户确认测试通过：普通Ask/Auto命令在原沙箱直跑，危险/显式扩权按审批规则处理，Full仍受策略禁止；不重启P1–P4。
- 权限界面、人工摘要/详情、Auto非模态和策略拒绝工具节点已交付。本次反馈修订确认实际权限范围与理由清楚、技术信息进d详情、危险命令/宿主风险保留、正文/决策/帮助有空行、长内容有滚动提示。
- Thread自身模式、全局新建初值与进程临时默认是已交付底层基线；恢复已有Thread不套临时默认、不恢复动作批准。本次保留这些决定，不额外声称用户逐项重做了全部底层专项。
- 最后修订的既有证据为应用671、库460、Registry/Agent策略4项通过，权限UI31项、导出另1项通过；10组实际缓冲及独立复核通过，Windows安装版已替换。指纹见[反馈交付](../permissions/2026-11-06-permission-ui-delivery.md#用户反馈修正资源摘要与分区空行)。本次文档整理没有重跑Cargo或真实模型。

分批证据见[权限与默认值](../permissions/2026-11-06-permission-approval-delivery.md)、[命令策略](../permissions/2026-11-06-command-execution-policy-delivery.md)、[界面/反馈](../permissions/2026-11-06-permission-ui-delivery.md)。原计划、固定版本研究与旧H5归[历史包](../permissions/README.md)，不再作为实施入口。

## 现行入口与保留边界

现行规则归[权限契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)、[持久化契约](../../contracts/PERSISTENCE_CONTRACT.md#thread权限模式)、[界面契约](../../contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)；日常操作见[指南](../../guides/permission-approval.md)，回归入口见[命令能力](../../../capabilities/restricted-commands.md)与[TUI能力](../../../capabilities/tui-conversation.md)。

- 全局设置、规则DSL/prefix、额外profile/策略、网络域名/代理和专属reviewer平台继续按[Deferred](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#三级权限审批的范围外增强)选择，不是本轮必须补完的欠项。
- Mac原生、更多模型的reviewer质量/成本及原P5集中理解复核没有独立完整确认，归[专项验证与理解复核](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/DEFERRED.md#权限审批专项验证与理解复核)。不据Windows离线结果宣布全覆盖，也不据这些保留项撤销体验验收。
- 不兼容缺少有效权限旁路元数据的旧根Thread、不恢复批准缓存/活动请求、不因沙箱失败自动扩权，仍是现行边界，不作为新缺陷重做。
