# PermissionSandboxLab 工作入口

## 阅读顺序

先读 [README.md](README.md) 与 [docs/STATUS.md](docs/STATUS.md)；设计任务再读 [docs/DESIGN.md](docs/DESIGN.md)，场景实现与验收再读 [docs/EXPERIMENTS.md](docs/EXPERIMENTS.md)。其他文档按[职责导航](docs/README.md)读取，无需默认通读全部课程。

参与设计、实现或接手时，必须读工作区 [WORKFLOW.md](../WORKFLOW.md)。控制面由 Agent 依据已确认目标和参考语义起草完整行为方案，学习者集中纠偏，Agent 审查后在已确认范围内连续实施；学习者主动选择逐场景表达时再采用更细节奏。机械工作直接完成，验证后讲解，完整能力闭环时集中复核理解。已有对话中的设计表达直接复用，不重复索要确认。

实验契约位于 `D:\Program\codex\docs\learning\practice\0002-permission-sandbox-lab.md`。正式开始时按契约核对学习入口状态，并在 Codex 仓库通过 CodeGraph 重新定位源码与测试；工程内记录核对证据，不把契约中的路径当作已验证事实。

## 目标与边界

- 独立 Rust 实验工程，与 CodebaseAgent 并列，不引入跨工程源码依赖。
- 首版固定请求 + ScriptedReviewer + FakeExecutor；内存文件表逐操作检查有效权限。
- 用户已将原实验契约的 Once 改为 Turn；当前已扩展资源与命令批准的 Session 时效、持久操作规则。具体生命周期见 DESIGN.md，推进状态只看 STATUS.md，不按外部文档恢复 Once。
- 产品定位为可组合的权限与执行模拟场：组合条件和动作，由机制运行产生 trace 和状态变化。不得将报告案例固化为唯一流程，也不得由场景名直接返回预设结果。
- Fake 不是操作系统安全沙箱，不运行任意 Shell，不实现安全级平台隔离或完整 Shell 解析。
- 不接真实模型、API Key、网络、TUI 或 Agent 框架；不自行扩大真实执行范围。
- 拒绝不能通过换包装绕过；Forbidden 在审批前拦截，普通审批不能覆盖它。
- 学习者先解释场景预期、授权范围、错误分类与重试理由，再审阅关键分支；AI 可以生成样板和整理证据，不替代学习者验收。
- 改变行为契约前先解释理由。实现事实、验证证据、未决问题和下一动作写入 docs/STATUS.md。
- Fake 验收完成后才开展受控真实观察；两种证据分别记录。真实观察只用明确的新建实验目录与现成沙箱，不发布、远程写入或删除真实数据。

## 验证

配置切片允许读取用户指定的 UTF-8 TOML，并由 --init 创建新配置（不覆盖已有文件）。显式 FileRuleStore 使用宿主文件 I/O；CLI 按配置中的简单 .rules 文件名固定写本工程 `.lab/`（已忽略），不接受任意规则路径；测试只用独立临时文件。禁止把实验规则写入真实 Codex 配置。命令操作仍由内存文件表模拟；这不属于 M3 真实沙箱执行。

日常输入放 configs 或已忽略的 config.local.toml；纯测试场景构造与断言放 tests，不重新加入主运行入口。配置字段见 docs/CONFIGURATION.md。

行为修改使用 `cargo test --offline`，执行 `cargo fmt` 与 `cargo clippy --offline --all-targets -- -D warnings`。纯文档变更仅静态检查。启动和组合场景方法见 README；当前验证范围和下一动作只看 STATUS。所有命令在本工程目录执行。
