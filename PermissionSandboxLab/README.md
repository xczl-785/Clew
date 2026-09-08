# PermissionSandboxLab

可组合的权限与执行模拟场。自行定义结构化命令、Profile、ExecPolicy、审批答复和故障，由同一运行器产生 trace 与内存文件变化。无需模型、密钥或联网。

可以自定义已有操作的参数与组合；目前不接受任意 shell 命令，不提供操作系统安全隔离。详细范围见 [自定义场景与测试原理](docs/CUSTOM_SCENARIOS.md)。

## 阅读入口

| 想了解什么 | 阅读位置 |
| --- | --- |
| 当前工作、暂停状态与下一动作 | [STATUS](docs/STATUS.md) |
| 如何协作、实现与复核 | [工程规则](AGENTS.md)、[工作区 WORKFLOW](../WORKFLOW.md) |
| 当前运行模型与权限判定 | [DESIGN](docs/DESIGN.md) |
| 如何自定义输入、测试是否只是预设结果 | [CUSTOM_SCENARIOS](docs/CUSTOM_SCENARIOS.md) |
| 已运行的测试与 trace | [EXPERIMENTS](docs/EXPERIMENTS.md) |
| Codex 源码对照及实验差异 | [授权复用](docs/CODEX_AUTHORIZATION.md)、[持久规则](docs/CODEX_PERSISTENT_RULES.md) |
| 本轮复盘与文档治理结论 | [REVIEW](docs/REVIEW.md) |

## 运行

在本工程目录执行：

```powershell
cargo run --offline --example custom_scenario
cargo run --offline -- command-session
cargo test --offline
```

内置场景由 CLI 选择；新增自定义场景可直接调用库，不需要改运行核心。

| 场景名 | 观察内容 |
| --- | --- |
| `turn-grants` | 轮内资源复用、换轮失效 |
| `session-grants` | 资源跨轮复用、范围不扩张 |
| `command-session` | 完整请求缓存、申请变化后重新审批 |
| `partial-failure` | 前面操作成功、后面资源拒绝、旧写入保留 |
| `recovery` / `recovery-bad-artifact` / `recovery-disk-full` | 完整性核验、局部恢复与停止分支 |
| `persistent-save` / `persistent-reload` | 保存规则、新进程重载、组合请求逐项准入 |

持久演示先运行 save 再运行 reload；规则文件为本工程 `.lab/operation.rules`，已忽略。已有文件时 save 会直接命中规则，不重复审批。首次保存的记录在 [证据索引](docs/EXPERIMENTS.md)。宿主文件 I/O 只用于显式规则存储；场景命令的读写仍在内存中。

CLI 返回 0 表示实验运行完成，可能包含预期的模拟拒绝；未知参数或场景/存储配置错误返回 2。测试断言负责验证期望行为。

原实践契约：[0002](../../codex/docs/learning/practice/0002-permission-sandbox-lab.md)。用户已明确用 Turn 替代原 Once；工程状态不从外部账本推断。旧文档的过程记录仅从 [历史入口](docs/history/README.md) 追溯。
