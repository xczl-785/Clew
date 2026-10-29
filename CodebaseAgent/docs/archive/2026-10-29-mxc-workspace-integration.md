# MXC 内置 crate 迁移交付（2026-10-29）

用户批准把原兄弟工程 `RestrictedExecutionMxc` 的源码纳入 CBA；目标是同一工程构建、维护和交付，同时保留有限黑盒接口与独立 helper 进程。当前状态归 [STATUS](../STATUS.md)，使用入口归[模块 README](../../crates/restricted-execution-mxc/README.md)。

## 实现与边界

- 源码、测试、来源和许可迁入 `crates/restricted-execution-mxc`，加入 CBA Cargo workspace，共用根 Cargo.lock；删除独立 workspace 声明和旧活动锁。
- CBA 仍经 `src/restricted_execution.rs` 消费模块接口。模块 src/tests 共 18 文件与迁移前内容一致，未修改权限、协议、进程生命周期或工具行为。
- 应用与 helper 使用两次明确 package 的 Cargo 构建；安装脚本保留分开的目标目录。应用默认依赖树不包含 MXC SDK。一次 workspace/all-features 构建不提供这项 feature 隔离保证。
- 原 CBA 锁定包版本全部保留，新增 32 包。helper 部分公共依赖改用共享锁兼容版本，完整差异和许可证据见[锁迁移审查](../../crates/restricted-execution-mxc/licenses/WORKSPACE-MIGRATION.md)。MXC git revision 和 tracelogging pin 不变。
- 旧 target、local 和独立 Cargo.lock 保存在忽略目录 `local/mxc-preintegration-artifacts`，仅作本机历史资料，构建无此依赖。
- 模块当前状态统一归 CBA；提取任务和旧交付证据保留历史语境。独立导出脚本生成最小 workspace 副本，不恢复并列工程维护。

## 验证

以下均在迁移后的源码和共享锁上执行：

| 检查 | 结果 |
| --- | --- |
| 模块 host / helper lib 测试 | 14 / 18 项通过 |
| CBA permission_boundaries | 3 项通过 |
| CBA run_command，显式指向本次安装的 helper | 5 项通过，含真实权限限制、取消回收、截断和超时 |
| 模块 helper 全目标 Clippy，`-D warnings` | 通过 |
| workspace `cargo fmt --all -- --check` | 通过 |
| Windows 主安装脚本 | 完成 app/helper 分开构建及安装；补齐许可后再次 SkipBuild 同步材料 |
| 应用与 helper 安装文件 | 与各自构建产物 SHA256 一致 |
| installer 与模块脚本回归 | 两组 PowerShell 回归通过，含失败与路径边界 |
| 独立导出包 | `local/mxc-workspace-stage-verified`：761 文件哈希清单通过；子集锁无新版本，locked/offline metadata 与 helper 全目标 check 通过 |
| 导出 helper 原生部署测试 | `verify-deployment.ps1 -Offline`：1 项通过 |

构建及安装产物 SHA256：

```text
codebase-agent.exe eb3ac0a933b183971003883ab948eb3a55ec84b65546000075d5f0c2ed699dc1
mxc-helper.exe    8c57d1000b0eabed6937d155d6af0d42c4efc99d4e68111ade4a6f4f25291926
```

此轮为结构迁移，未重复前次完整 Harness 回归；对变更相关的构建、路径、模块和真实命令闭环做定向验证。UNC、断开盘、新挂载卷等前次未完整验证的限制仍保留；审批、旧工具秘密文件过滤迁移以及整个 0009 的用户理解复核仍未关闭。
