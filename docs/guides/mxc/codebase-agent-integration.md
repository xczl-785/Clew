# Clew 内置 MXC crate 接入

本文件说明内置 `crates/restricted-execution-mxc` 与 Clew 的接口、构建和验证边界。模块底层来源和策略见 [SOURCES](../../../crates/restricted-execution-mxc/docs/SOURCES.md)/[README](../../../crates/restricted-execution-mxc/README.md)，当前产品 `run_command` 行为归 [Clew 权限执行契约](../../contracts/PERMISSION_EXECUTION_CONTRACT.md)，当前进度归 [Clew STATUS](../../STATUS.md)。最初独立剥离和内部夹具接入的历史证据保留在验证报告，不决定现在的源码布局。审批交互见[权限审批指南](../permission-approval.md)。

## 调用与资源所有权

应用 `src/restricted_execution.rs::MxcExecutionAdapter` 接收宿主已经确定的不可变请求，返回 `ManagedToolJob`。模型提交命令文本，宿主构造解释器 argv；模型不选择 helper 或策略。内置 crate 只持执行资源，不依赖 Agent/Turn/History 类型。

`ToolExecutionRuntime` 先准入再启动 Worker；Worker 独占模块 `Execution`。`complete` 等线程退出和资源确认后交付结果，`publish` 可提前反馈超时/观察未确认而不释放容量。后续清理只影响运行诊断，不补写第二个 Output。取消由既有 Agent 逻辑及时收口，迟到结果被隔离。

长命令也可先publish正在运行的身份，由应用command_sessions管理poll/stop的新Call/Output；原Worker仍唯一拥有Execution与permit。`Execution::take_output(maximum_bytes)`提供消费式增量捕获，每流64KiB缓冲，返回起止byte offset、available_end_offset及丢弃区间；不足上限的剩余输出保留，旧observe/Snapshot头部输出语义不变。模块不持有Agent身份或History，helper控制协议没有因此扩展。

观察失败会继续持有 owner 并请求清理。managed Worker panic 或启动错误无法取得资源确认时，域保留 quarantine 容量和互斥占位，不能伪造清理成功；该保守占位仅随进程执行域结束解除。正常退出的旧同步只读 Worker 保持原行为。应用退出请求关闭运行域准入并发送取消，不补造 TurnCancelled；硬退出由模块 Job 机制兜底。

## 安装与依赖

启动前校验、编码、限长及 helper 预检由模块唯一拥有。应用只检查自身超时选项，并按 `StartError` 映射结果：InvalidRequest/HelperUnavailable/NotStarted 完成一次失败并释放容量，Unconfirmed 保持 quarantine。消费者不再理解内部 JSON 上限。

Clew 在 Windows 引用本 workspace 的 `crates/restricted-execution-mxc`，显式 `default-features = false`；不引用 Codex 源码。应用、模块共用根 `Cargo.lock` 和 `target`，不维护第二份模块锁。Windows `scripts/package-tui.ps1` 分两次 Cargo 调用构建应用与 helper，只有后者启用 `helper-backend`，全部产物/许可齐备后 staging，再打包或显式安装。不要把两次构建合为一次 `--workspace --all-features` 调用：Cargo feature 统一会把 SDK 加入宿主构建，破坏依赖边界。

helper 位于应用可执行文件旁 `mxc/0.1.0/mxc-helper.exe`，附带许可、来源和两套依赖库存。定位只按 `current_exe`，不搜索 PATH、cwd 或源码树。helper 缺失明确失败。共享锁文件保存统一解析结果，但应用与 helper 的实际依赖闭包仍不同，见 `licenses/consumer-DEPENDENCIES.md` 和 `licenses/DEPENDENCIES.md`。

## 验证入口

在 Clew 使用其可用 Cargo 缓存执行：

```powershell
cargo test --locked --offline --lib
cargo test --locked --offline --test tool_execution_lifecycle --test turn_cancellation --test parallel_tool_scheduling --test coordination_tools
```

真实受控测试需先构建本模块 `mxc-helper`、`mxc-fixture`，在 Clew 以测试环境变量显式提供两个绝对路径：

```powershell
# MXC_TEST_HELPER / MXC_TEST_FIXTURE 仅被 integration test 读取。
cargo test --locked --offline --test restricted_execution_mxc -- --ignored --test-threads=1
```

测试经过真实 Agent、Worker、MXC、History 链路，检查参数环境、exit 1、运行超时与清理、一次 Call/Output。确定性替身另检验未确认清理仍占容量、Exclusive 拒绝、取消及时返回和迟到结果隔离。

隔离验证可使用 `scripts/package-tui.ps1 -StageDir <隔离目录>/bin`；若要验证归档安装，先打包，再调用 `scripts/install.ps1 -Archive <zip> -InstallDir <隔离目录>/bin -NoPathUpdate`。将编译出的 integration-test exe 复制到该 bin，设置测试开关 `MXC_TEST_USE_INSTALLED=1` 后，从其他 cwd 运行同一具名测试，可核对真实安装位置解析；该开关不进入生产适配。

## 收口边界

原独立接入的网络证据覆盖本机 IPv4/IPv6 loopback 及本机网卡监听器；HostLoopback 是宿主通信能力，不是仅 127/8 或 ::1。外部目的地、所有入站/DNS组合未全面覆盖。后续只读卷根与 junction 的新增证据见[只读卷快照](readonly-volume-snapshot.md)，不以首轮报告推断这些增量是否完成。UNC、精确父死竞态和非 Windows 等未覆盖部分仍须明确记录。PTY、后台服务、glob、卷根写和自动平台授权不在当前接口承诺内。

历史实际运行命令与结果见 [2026-10-28 验证](../../archive/mxc/validation-2026-10-28.md)，当前完成情况见 [Clew STATUS](../../STATUS.md)。迁移布局不自动补齐原先未验证的场景。
