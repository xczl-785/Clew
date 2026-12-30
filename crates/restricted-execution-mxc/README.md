# RestrictedExecutionMxc

Clew 内置的 Windows MXC 执行 crate，源码位于 `crates/restricted-execution-mxc`，与应用共用 workspace、`Cargo.lock` 和构建目录。它保留独立的请求与执行接口，不依赖 Agent/Turn/History 类型，也不依赖 Codex 安装、源码路径或 workspace。固定 MXC 后端提交为 `6cd3d58f05d3447e67109cfb75e042803b843ca4`。

当前进度和下一步只看 [Clew STATUS](../../docs/STATUS.md)。模块工作规则见 [AGENTS](AGENTS.md)，产品权限行为见 [权限执行契约](../../docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)，应用适配与验证入口见 [接入说明](../../docs/guides/mxc/codebase-agent-integration.md)。调查、来源、接口说明和历史验证的职责与阅读路线见 [模块文档索引](../../docs/archive/mxc/README.md)。

## 使用与维护边界

调用方提供权限及命令请求；`Execution` 持有 helper、外层 Job 和输出管道，helper 持有受限业务进程。业务退出、结果交付与资源回收分别表达。取消请求不等于终止确认；不自动重试、不退回普通执行，不允许 ACL 修改回退。

持续的受管标准流使用 `StdioExecution`。启动请求通过独立管道送给 helper，调用方等待私有控制通道确认启动后驱动业务标准流。关闭时由同一外层 Job 回收进程树，查询到 Job 为空才确认回收。

默认请求使用显式绝对路径的 write/read/deny 列表；[只读卷快照](../../docs/guides/mxc/readonly-volume-snapshot.md)须显式启用，旧显式模式不会自动扩大读取范围。卷根读取按后端转换处理，卷根写、完整符号路径语言、glob 和自动平台目录授权不属于本接口。启动快照描述授权集合生成时点，不承诺运行中新建卷根直属目录必定不可读；已有本机观察及未覆盖环境见该报告。

网络模式为 `Deny`、`Allow`、`HostLoopback`。后者是 MXC 的宿主通信能力，既有实测包含 IPv4/IPv6 loopback 与本机网卡地址，不是只允许 127/8、::1 或指定代理端口。外部网络、DNS 和所有入站组合未全面验证。

`ProfileDefault` 使用后端用户 profile 环境；空 `Explicit` 环境明确拒绝，`SystemDrive` 与 `LOCALAPPDATA` 保留宿主值。创建阶段的 `StartError::{InvalidRequest,HelperUnavailable,NotStarted}` 表示确认未创建 helper。标准流的启动等待阶段也会返回 helper 对业务进程的明确拒绝。`Unconfirmed` 表示执行事实或回收未确认；应用不可把它当作安全重试依据。

显式策略条目沿用 Codex/MXC 对对象别名冲突的收紧，不承诺发现同一文件的所有名字。历史讨论见 [hardlink 调查](../../docs/archive/mxc/hardlink-investigation.md)。PTY、后台服务保活和非 Windows 执行未承诺；有限夹具结果不是通用安全保证，来源限制见 [依赖调查](../../docs/archive/mxc/source-dependencies.md)。

## 构建与安装

日常安装统一从 **Clew 根目录**执行：

```powershell
.\scripts\package-tui.ps1 -Install
```

应用与 helper 共用锁文件，但必须分两次 Cargo 调用。应用依赖使用 `default-features = false`；SDK 与原生转换仅在 helper 的 `helper-backend` feature 下构建。不要用一次 `--workspace --all-features` 构建两个目标，否则 Cargo feature 统一会破坏宿主依赖边界。

在 Clew 根目录手工构建的等价顺序：

```powershell
cargo build --locked -p clew
cargo build --locked -p restricted-execution-mxc --features helper-backend --bin mxc-helper --bin mxc-capabilities
```

依赖缓存齐备后可各自追加 `--offline`。安装脚本负责将 helper 与许可放入应用旁 `mxc/0.1.0/`；运行时只按 `current_exe` 定位，不搜索 PATH、cwd 或源码树。当前构建/安装验证结果归 Clew 状态及交付记录，目录迁移本身不是重新验证的证据。

## 模块验证

在本 crate 目录执行；脚本定位 Clew workspace 并选择本包，继承调用者的 Cargo 环境：

```powershell
.\scripts\verify.ps1 -ValidateOnly
.\scripts\verify.ps1 -Offline
```

默认验证不把 ignored 原生测试算作通过。明确准备受控 Windows 原生测试时使用：

```powershell
.\scripts\verify.ps1 -Offline -NativeFixtures
```

原生探针须在支持 MXC 的执行环境运行；后端不可用应报告失败，不修改系统权限或回退普通执行来演示成功。卷根测试要求 `MXC_TEST_VOLUME_ROOT` 指向安全可写的测试卷；本机网卡场景要求 `MXC_TEST_NONLOOPBACK_ADDRESS` 为已有本机 IPv4 地址。缺少前提的场景列为未覆盖，不默认算通过。

`mxc-capabilities.exe` 会加载系统 API 并创建/关闭空 PSEC，并非纯版本查询；记录实际执行环境，不根据 Windows build 或另一个上下文的结果推断可用。实际接口和生命周期验证见 [应用生命周期](../../docs/archive/mxc/application-lifecycle.md)、[helper 所有权](../../docs/archive/mxc/helper-ownership-design.md)和[卷快照记录](../../docs/guides/mxc/readonly-volume-snapshot.md)。

## 可选导出包与历史资料

`scripts/stage.ps1` 用于生成带 helper、许可和最小源码 workspace 的导出包，不是第二个维护工程，也不是日常安装入口。它复制已有构建产物，不替代构建和运行验证；默认输出位于 Clew 的 `local/mxc-stage`，目标参数相对 Clew 根目录。使用前先构建所需 helper/capabilities，输出到新的目录，避免混用旧产物。

```powershell
.\scripts\stage.ps1 -ValidateOnly
.\scripts\stage.ps1 -Destination local/mxc-stage-next
```

stage 在包根保留原应用锁 `workspace.Cargo.lock`，为 `source/` 的最小 workspace 生成裁剪锁，并检查每项 name/version/source/checksum 均来自根锁；因此 staging 需要 Cargo 及已有索引缓存，但不编译、不联网。包内 `BUNDLE.md` 说明导出结构。它不是全依赖 vendor 包，后续源码构建仍需依赖缓存或网络；不能据打包成功宣称业务执行已通过。

原独立工程的 target/local/lock 本机材料已移至 Clew 忽略目录 `local/mxc-preintegration-artifacts/`。下列资料保留原提交、绝对路径、测试数字和阶段语境，不能作为当前源码布局或待办：

- [原剥离任务书](../../docs/archive/mxc/codex-mxc-extraction-task.md)、[原实施计划](../../docs/archive/mxc/IMPLEMENTATION_PLAN.md)、[原状态快照](../../docs/archive/mxc/extraction-status-history.md)
- [原交付清单](../../docs/archive/mxc/DELIVERY.md)、[2026-10-28 验证](../../docs/archive/mxc/validation-2026-10-28.md)、[2026-10-29 验证](../../docs/archive/mxc/validation-2026-10-29.md)
- [剥离忠实度复核](../../docs/archive/mxc/extraction-fidelity-review.md)、[来源与修改记录](docs/SOURCES.md)、[第三方声明](THIRD_PARTY_NOTICES.md)

内置 crate 仍保留来源、许可和黑盒接口边界；迁移只改变源码归属、构建组织与当前状态入口，不追认历史未验证场景。
