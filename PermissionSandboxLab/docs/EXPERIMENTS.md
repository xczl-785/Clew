# 最终验证覆盖与证据

截至 2026-09-14，约定范围的验证已完成。本文供读者判断每项结论由什么证据支持；最终阶段和理解复核归 [STATUS](STATUS.md)，机制归 [DESIGN](DESIGN.md)。Fake、真实运行和源码静态阅读分别记录，历史计数和准备过程见 [累计验证快照](history/experiments-completed-3903ad0.md.txt)。

## M3 真实沙箱观察

运行 `20260914T061701Z-8d15c646`，CLI 0.153.4。按用户决定使用管理员启动（admin=true、restricted=false），unelevated 后端、隔离 CODEX_HOME、显式 m3 Profile；非管理员对照跳过。没有修改真实 Codex 配置、接模型/API 或自动重试。

| 观察 | 实际结果 |
| --- | --- |
| 允许写入 | 退出 0，输入与输出均为完整的 `M3 input\n` |
| 单独越界写入 | 退出 21，UnauthorizedAccessException / 0x80070005，目标不存在 |
| 先写后拒绝 | 前序标记 `M3 prior effect\n` 完整保留，随后越界写入被拒绝，目标不存在 |

三项均有子进程事件、无超时、stderr 为空。Agent 回核请求、原始输出、前置状态、现场文件字节和沙箱日志；27 份原文件及 SHA-256 清单见 [真实观察报告](evidence/m3-observation-20260914/README.md)。退出 21 为探针约定码，不是通用沙箱错误码。中文异常摘要存在编码损失，原始字节保留，事件、异常类型和 HResult 完整。

前置历史证据：[工具环境启动失败](evidence/m3-readiness-20260911/README.md)、[用户终端启动成功](evidence/m3-readiness-success-20260911/README.md)、[入口误探测](evidence/m3-entry-probe-20260911.txt)。它们区分启动失败与访问拒绝，不作为额外待办；readiness 当时没有采集 admin，不能称为非管理员成功对照。

## Fake 与工程验证

最近完整工程检查为 2026-09-14：`cargo test --offline` 的 66 项集成测试、cargo fmt、全目标离线 Clippy 通过。Python 4 项证据判读测试和三份生成 PowerShell 脚本语法检查通过；这些检查不替代真实沙箱观察。

| 测试 | 数量 | 覆盖 |
| --- | --- | --- |
| [scenarios.rs](../tests/scenarios.rs) | 15 | 逐操作权限、事件顺序、禁令、部分失败、审批及场景组合 |
| [recovery.rs](../tests/recovery.rs) | 11 | 原结果先返回、字节核验、新 Call 局部继续、不重放已完成操作 |
| [session.rs](../tests/session.rs) | 6 | 资源授权时效、跨轮使用、权限失效不回滚文件 |
| [command_session.rs](../tests/command_session.rs) | 6 | 命令缓存完整键、资源与命令审批独立 |
| [persistent.rs](../tests/persistent.rs) | 7 | 规则保存/重载、组合匹配、失败不生效 |
| [configuration.rs](../tests/configuration.rs) | 5 | 配置解析、校验、初始化不覆盖、字节及故障输入 |
| [config_cli.rs](../tests/config_cli.rs) | 1 | 改配置影响真实 CLI 的模拟结果 |
| [custom_scenario.rs](../tests/custom_scenario.rs) | 1 | 多组自定义条件由通用机制计算结果 |
| [execution_retry.rs](../tests/execution_retry.rs) | 14 | 有界权限恢复、部分/零字节写入、非文件副作用、未知结果不重试 |

Fake trace 是内存文件和模拟事件；规则存储另含宿主 I/O，不能解释为 OS 隔离证据。

| 原始 trace | 说明 |
| --- | --- |
| [turn-grants](evidence/turn-grants.txt)、[session-grants](evidence/session-grants.txt) | 授权失效或跨轮复用与产物生命周期分离 |
| [command-session](evidence/command-session.txt) | 相同审批键复用，扩大申请重新审批 |
| [partial-failure](evidence/partial-failure.txt) | 失败保留前序效果 |
| [recovery](evidence/recovery.txt)、[M2 完整归档](evidence/m2-closeout-recovery.txt) | 核验后新 Call 只继续剩余操作，日志不重复 |
| [recovery-bad-artifact](evidence/recovery-bad-artifact.txt) | 独立期望不匹配，无继续调用；不是写入故障 |
| [recovery-disk-full](evidence/recovery-disk-full.txt) | 普通失败保留部分目标，不触发权限恢复 |
| [persistent-save](evidence/persistent-save.txt)、[persistent-reload](evidence/persistent-reload.txt) | 持久规则保存和新进程重载 |
| [internal-retry](evidence/internal-retry.txt) | 同一 Call 内资源批准后第二次 Attempt 成功，仅一次最终结果 |

持久演示运行方法见 [配置入口](../configs/README.md)；已有 `.lab/operation.rules` 会改变首次保存条件，不能把重复运行当作首次保存证据。测试采用独立临时文件。

## Codex 静态证据与结论边界

源码快照 `2c9ab84edb3c551b8ae300832631ec7004189efd` 的正常执行、审批请求/答复、早期与后期拒绝返回链及相关测试已静态核对，见 [主链补核](CODEX_EXECUTION_RETRY.md#2026-09-11-主链补核正常执行审批与沙箱拒绝)。没有运行 Codex 上游测试，不把本工程 66 项测试计入上游验证，也不假定源码快照与安装 CLI 完全相同。

M3 支持指定管理员启动环境与夹具的文件边界结论；不覆盖完整有效权限、网络隔离、非管理员运行、任意 Shell 错误分类、全部缓存字段变化、真实 Agent 审批/内部重试链或全平台安全性。这些是结论限制，不构成未完成的本实验任务。
