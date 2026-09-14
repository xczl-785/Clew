# PermissionSandboxLab

可组合的权限与执行模拟场。编辑 TOML 中的命令、Profile、ExecPolicy 和审批答复，运行后观察真实计算出的模拟结果、判定 trace 和虚拟文件变化。命令支持读、写、追加、复制和模拟网络；不执行任意 shell，不提供操作系统隔离。

## 开始使用

在本工程目录执行：

```powershell
cargo run --offline -- --init
# 编辑生成的 config.local.toml，再运行：
cargo run --offline
```

个人配置带中文注释，已被 Git 忽略；初始化不会覆盖已有文件。把 `profile.write` 从 `["/output"]` 改为 `[]`，重新运行即可观察复制从成功变为资源拒绝。配置无需重新生成，每次运行重新读取。

也可以直接运行参考配置，或只校验不执行：

```powershell
cargo run --offline -- configs/session-grants.toml
cargo run --offline -- --check config.local.toml
```

首次在新机器构建需运行 `cargo fetch` 下载 Cargo.lock 锁定的 Serde/TOML 依赖；之后可离线运行。命令中的文件路径均为虚拟路径；宿主 I/O 只用于读取/初始化配置与显式规则存储。

## 阅读入口

| 想了解什么 | 阅读位置 |
| --- | --- |
| 配置怎么写、各字段与错误的含义 | [配置说明](docs/CONFIGURATION.md) |
| 可复制修改的完整场景 | [配置目录](configs/README.md) |
| 实验最终状态与完成边界 | [STATUS](docs/STATUS.md) |
| M2 阶段验收及当时的 M3 入口设计 | [M2_CLOSEOUT](docs/M2_CLOSEOUT.md) |
| M3 真实观察结果与证据边界 | [观察报告](docs/evidence/m3-observation-20260914/README.md) |
| 如何协作、实现与复核 | [工程规则](AGENTS.md)、[工作区 WORKFLOW](../WORKFLOW.md) |
| 当前权限判定与生命周期 | [DESIGN](docs/DESIGN.md) |
| 自定义范围、自动测试原理 | [CUSTOM_SCENARIOS](docs/CUSTOM_SCENARIOS.md) |
| 当前验证覆盖与历史 trace | [EXPERIMENTS](docs/EXPERIMENTS.md) |
| Codex 源码对照及差异 | [授权复用](docs/CODEX_AUTHORIZATION.md)、[持久规则](docs/CODEX_PERSISTENT_RULES.md) |
| 执行方式选择与工具内部重试 | [源码对照](docs/CODEX_EXECUTION_RETRY.md) |
| 文档职责、治理记录与历史追溯 | [文档导航](docs/README.md)、[历史入口](docs/history/README.md) |

运行入口只加载配置和展示结果，不含测试断言。自动回归运行 `cargo test --offline`；纯测试样板和断言位于 tests，原固定场景已移出 src。CLI 退出码 0 表示实验完成，可包含模拟拒绝；参数、配置或存储错误返回 2。

持久规则参考配置按 save、reload 顺序运行，共用已忽略的 `.lab/operation.rules`；已有规则时 save 可能直接命中，无需审批。M0–M3 已在约定范围内完成：独立 M3 脚本通过现成 Codex 沙箱观察允许写入、越界拒绝和前序副作用保留，采用管理员启动条件；证据归档及学习者理解复核完成。当前无必做实验任务，范围限制见 STATUS。

原实践契约：[0002](../../codex/docs/learning/practice/0002-permission-sandbox-lab.md)。用户已明确用 Turn 替代原 Once；工程状态不从外部账本推断。旧过程记录从 [历史入口](docs/history/README.md) 追溯。
