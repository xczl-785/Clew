# RestrictedExecutionMxc

独立提取 Codex Windows 原生 MXC 执行链的 Rust 模块及自有 helper。固定后端提交 `6cd3d58f05d3447e67109cfb75e042803b843ca4`，不依赖 Codex 安装、源码路径或 workspace。CodebaseAgent 通过应用侧薄适配消费本模块；当前交付进度只看 [STATUS](docs/STATUS.md)。

文件策略沿用 Codex/MXC 对显式策略条目的别名冲突收紧规则，不承诺发现并拒绝同一文件的所有名字。此前额外验收门槛已撤回；历史实测见[调查](docs/hardlink-investigation.md)。

现支持显式启用[只读卷快照](docs/readonly-volume-snapshot.md)，旧显式路径请求默认不变。广泛读取保留显式 write/readonly/deny 边界；运行中新目录的读能力不能仅凭上游注释推断。原生卷根夹具要求明确设置 `MXC_TEST_VOLUME_ROOT` 为安全可写测试卷，否则不运行该项。

- [Agent 入口](AGENTS.md)
- [当前状态](docs/STATUS.md)
- [交付清单与接手入口](docs/DELIVERY.md)
- [零阶段评估](docs/phase-zero-assessment.md)
- [范围与验收任务书](docs/codex-mxc-extraction-task.md)
- [后端职责边界](docs/restricted-execution-boundary.md)
- [前轮 SDK 适配评估](docs/mxc-compatibility-assessment.md)
- [权限接入课程背景](docs/0009-permission-sandbox-integration.md)

## 使用边界

调用方提供明确策略，`Execution` 持有 helper、外层 Job 和输出管道；helper 持有受限业务进程。业务退出与资源回收是不同事实，取消请求不等于终止确认。不自动重试、不退回普通执行、不允许宿主 ACL 修改回退。

当前输入使用明确的绝对路径列表，以及 `Deny`、`Allow`、`HostLoopback` 网络模式。`HostLoopback` 是 MXC 的宿主通信能力，实测包括 IPv4/IPv6 loopback 与本机网卡地址；并非只允许 127/8、::1 或某个代理端口。普通出入站策略与宿主通信由后端分别处理，外部网络与入站全场景未逐项验证。暂不支持 glob、卷根授权、符号路径或自动添加平台目录。`ProfileDefault` 使用后端用户 profile 环境；空的 `Explicit` 环境明确拒绝，`SystemDrive` 与 `LOCALAPPDATA` 保留宿主值。

API 存在某项策略或生命周期方法，不代表其真实限制已经验收。PTY、后台服务保活、其他平台和完整权限产品未承诺。固定 MXC 来源仍含 preview 与安全边界限制说明，参见 [来源调查](docs/source-dependencies.md)；不得把有限夹具结果扩大为通用安全保证。

## 构建与普通验证

默认构建只包含宿主请求、执行监督和控制事实；MXC SDK 与原生转换仅在显式 `helper-backend` 构建启用。应用依赖声明 `default-features = false`，helper 单独使用模块锁文件构建。

`Execution::start` 返回 `StartError`：`InvalidRequest`、`HelperUnavailable`、`NotStarted` 均确认未创建 helper；`Unconfirmed` 表示创建后执行/回收无法确认。应用无需重复 JSON 编码、长度或 helper 文件检查；未确认仍保留执行域占位。

在本目录使用 Rust/Cargo 与 Windows MSVC 工具链。已锁定依赖；第一次获取需要网络，脚本将依赖缓存放在忽略的 `local/cargo-home`，不修改全局配置。

```powershell
# fmt、check及默认测试；不运行标为 ignored 的真实进程夹具。
.\scripts\verify.ps1

# 缓存齐备后离线验证。
.\scripts\verify.ps1 -Offline

# 只检查脚本输入，不构建或测试。
.\scripts\verify.ps1 -ValidateOnly
```

实际执行受当前环境权限约束。若工具环境阻止网络获取或原生能力，不通过修改系统权限、关闭隔离或静默回退演示成功；所需授权在工具层处理。

## 显式原生验证

默认 `cargo test` 仅验证宿主部分；启用 `--features helper-backend` 后才构建后端和原生测试目标，其原生夹具仍为 ignored。只有明确准备进行受控 Windows 验证时才运行：

```powershell
.\scripts\verify.ps1 -Offline -NativeFixtures
```

这会额外串行运行 `tests/execution.rs` 和 `tests/parent_death.rs` 的 `--ignored` 夹具，其中既有外层 Job 的可控进程验证，也有真实 PSEC workload。后端不可用是门槛失败，不是测试通过或自动 skip。测试只允许操作本工程定义的临时夹具和受控端点。

宿主网卡地址场景须先将 `MXC_TEST_NONLOOPBACK_ADDRESS` 设置为本机已有的非 loopback IPv4 地址；夹具只在该地址创建临时监听器，不连接外部站点。缺少地址会明确失败，不记为覆盖通过；测试后恢复该环境变量。

`mxc-capabilities.exe` 会加载系统 API，并尝试创建/关闭空 PSEC；它不是纯版本查询，也不代表完整策略有效。已有调查观察到工具沙箱内 `psec_create_close=false`、经授权宿主环境为 `true`，因此应记录实际执行上下文。不能仅依据 Windows build 判断可用，或把一个上下文的结果推广到另一个上下文。

## 独立交付目录

显式构建两个交付程序后再 staging。脚本只复制已有产物，不编译、不运行、不全局安装、不修改 PATH，也不删除旧目录。

```powershell
$previousCargoHome = $env:CARGO_HOME
try {
    $env:CARGO_HOME = Join-Path (Get-Location) 'local/cargo-home'
    cargo build --locked --offline --features helper-backend --bin mxc-helper --bin mxc-capabilities
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
} finally {
    $env:CARGO_HOME = $previousCargoHome
}

.\scripts\stage.ps1 -ValidateOnly
.\scripts\stage.ps1
# 后续交付使用新目录，避免混入旧产物。
.\scripts\stage.ps1 -Destination local/stage-next
```

目标必须是工作区内尚不存在的新目录；工程内部只允许 `local/` 下的目录，且拒绝 reparse-point 祖先。默认输出 `local/stage/`：

```text
bin/                 mxc-helper.exe、mxc-capabilities.exe
source/              独立 Cargo 源码、lock、测试与文档
licenses/            后端及依赖许可材料
LICENSE、NOTICE、THIRD_PARTY_NOTICES.md
SHA256SUMS.txt        已复制文件的 SHA-256 清单
```

Rust 消费方从源码 crate 构建，显式向 `Execution::start` 提供 helper 绝对路径；无需部署不稳定的 `.rlib` 编译产物。`mxc-fixture` 是测试程序，不进入 `bin/` 交付目录。staging 不证明二进制与当前源码一致，交付前须先构建并验证相同版本；它也不代表 P3/P4 或整体实践验收通过。release 构建可配合 `stage.ps1 -Profile release`。

源码包独立构建仍需 Cargo 依赖缓存或网络，它不是全依赖离线 vendor 包。开发文档的工作区链接用于追溯，不构成运行依赖。

交付包运行验证使用 `.\scripts\verify-deployment.ps1 -StageRoot local/stage-final -Offline`：先核对完整 SHA256 清单，再明确启动包内 helper，验证参数、非零退出、双路输出与资源回收。测试专用 helper 路径覆盖不会进入生产运行逻辑。

更多证据：[渐进式计划](docs/IMPLEMENTATION_PLAN.md)、[helper 所有权设计](docs/helper-ownership-design.md)、[来源与修改记录](docs/SOURCES.md)、[第三方许可](THIRD_PARTY_NOTICES.md)。
