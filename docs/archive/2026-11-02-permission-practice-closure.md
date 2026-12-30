# 009 回顾与本轮收口

2026-11-02，用户安排本对话完成回顾、梳理、文档治理并推送，008 在下一 thread 推动。本记录封存本地已确认范围的 009，不宣称实现完整 Codex 权限产品，也不以文档整理代替逐项测试或学习者独立讲解。

## 这次建立了什么

起点是参考 Codex 已有权限与沙盒设计，在 CodebaseAgent 中适配并学习 Harness 的控制机制。工作区是默认操作范围，其他目录由权限决定；不是围绕临时测试输出目录设计权限。MXC 是有限黑盒后端，策略、工具与会话生命周期由 CBA 自己拥有。

一次正常执行链是：宿主配置和工作区生成 EffectivePermissions → 模型提出 run_command → 工具循环先记录 Call → 执行适配层准备命令并交给 MXC helper → 受限进程执行 → 记录对应 Output → 模型根据结果继续。权限不由模型参数、历史记录或仓库文本授予。

| 层次 | 本次职责与边界 |
| --- | --- |
| 权限 | 解析默认范围及 readonly/readwrite/deny，形成会话快照 |
| 工具 | run_command 提供命令入口；读取、列举、查找、搜索仍是各自的只读工具 |
| 执行适配 | 把有效权限映射到后端，准备 PowerShell、cwd、UTF-8，管理结果与生命周期；不能保真的规则拒绝执行 |
| MXC | 独立 crate 与 helper，兑现进程及子进程的系统限制；不识别业务秘密文件，不拥有审批产品逻辑 |
| 仓库访问 | RepositoryAccess 组合仓库身份和有效权限，读取前及枚举过程中检查；命令沙盒不自动覆盖宿主 I/O |
| 会话与历史 | 存活会话冻结权限、子方继承；新建/重开/重启恢复按当前配置重算；历史保存事实，不恢复授权、不重放旧命令 |

结构上保留独立后端边界，源码已纳入 CBA workspace 的 `crates/restricted-execution-mxc`，共用 Cargo.lock；应用和 helper 分开构建，不再依赖旁边独立工程才能运行。

## 验证与实际修正

- 基础 P0–P3 的工具闭环、原生边界和测试证据见[基础交付](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-29-permission-execution-delivery.md)，内置集成见[迁移记录](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-29-mxc-workspace-integration.md)。
- 根直属规则、缺失只读路径、别名以及仓库四工具迁移见[原生对照](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-29-permission-migration-native-gap.md)。旧秘密文件名单已被有效权限判定替代，读取工具自身范围和只读职责保留。
- CGraph-main 第一轮实机报告覆盖只读、deny、批量过滤/分页、junction、外部路径、根元数据与子方当前快照；宿主核验原文件未被意外修改，原配置和夹具已恢复。原始材料在本机 `local/permission-acceptance-2a7871d/`，不能将其推导为完整生命周期覆盖。
- 后续 A、OLD/子方、NEW、REOPEN、RESTART 的生命周期验收和清理独立完成，见[验收记录](2026-11-02-permission-lifecycle-acceptance.md)。原会话、子方、新会话与恢复后的差别通过实际工具及宿主文件核验确认。
- 试用暴露的路径表示、编码、错误分类、语法解析及截断尾部问题在各自责任层修正；输入粘贴传输和[折叠显示](2026-11-02-paste-folding.md)属于已验收支线，不改变权限设计。

这些结果分别是历史自动化、原生测试及用户实机证据；本次文档收口没有重新运行全套测试，也不把各次测试数相加当作本次总数。

## 保留的边界

只读不等于保密，deny 不等于完全隐藏名称。命令父目录枚举与仓库工具过滤有已解释差异。工作区根四类元数据不等于任意嵌套同名目录都受保护；缺失 readonly 首次创建允许，后续已存在对象只读，显式 deny 是另一种规则。

非零退出不等于沙盒拒绝；rejection=null 也不等于操作没有受限。应结合结构化事实、具体异常和文件前后变化判断。配置权限快照与每条命令的后端物化快照不同，后者不承诺后来新建目录全部不可读。

审批、自动审查、全权限模式、PTY、持久后台命令、任意 glob/域名代理均未纳入本轮。UNC、断开盘、新挂载卷、网络完整矩阵等未获得本轮完整环境证据；生命周期追加哨兵只验证已完成命令，不能证明崩溃中未完成 Call 的所有竞争路径。未来实际需求涉及这些边界时再单独展开。

## 文档收口及下个 thread

当前行为由[权限契约](../contracts/PERMISSION_EXECUTION_CONTRACT.md)、[仓库规则](../../capabilities/bounded-repository-access.md#行为规则)拥有；结构见[架构总览](../architecture/ARCHITECTURE.md)，实际能力见[受限命令](../../capabilities/restricted-commands.md)，复测方法见[清单](../guides/permission-command-checklist.md)。原[提案](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-29-permission-execution-proposal.md)及[分阶段计划](https://github.com/xczl-785/AgentLab/blob/829e3b7c72c8f9967ad2eebdcca559e3baee68ec/CodebaseAgent/docs/archive/2026-10-29-permission-implementation-plan.md)只作历史追溯，不再成为开工指令。

本次治理范围限定于009、相关粘贴收口及008交接入口，保留其他Deferred和Closed专题；没有重新审计全工程文档或修改运行代码。检查冷启动入口、历史材料与当前职责分离、被移动材料内容保留及相对链接，不新建并行状态来源。

下个 thread 从 AGENTS → STATUS → PRACTICE_PLAN 的008入口开始，再读取关联Codex的0008任务书。先确定编码能力的行为和渐进范围，再实现；复用现有权限、执行、历史与取消机制，不另开裸跑路径。上游任务书中的审批措辞不覆盖本地审批后置的明确决定。此对话不启动008，不预定新的编辑协议或实现方案。
