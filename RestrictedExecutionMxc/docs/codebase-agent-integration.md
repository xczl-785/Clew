# CodebaseAgent 消费接入

本文件拥有最初内部受控工具夹具的接入方案及验证入口；模块底层来源和策略见 SOURCES/README。后续 0009 已在 CBA 扩展正常模型 `run_command` 入口，当前产品行为归 [CBA 权限执行契约](../../CodebaseAgent/docs/contracts/PERMISSION_EXECUTION_CONTRACT.md)，不据本页的初始夹具范围判断产品现状。审批界面和完整 0009 后续能力仍未开放。

## 调用与资源所有权

应用 `src/restricted_execution.rs::MxcExecutionAdapter` 接收宿主已经确定的不可变请求，返回 `ManagedToolJob`。模型不选择 helper、argv 或策略。独立模块只持执行资源，不依赖 Agent/Turn/History 类型。

`ToolExecutionRuntime` 先准入再启动 Worker；Worker 独占模块 `Execution`。`complete` 等线程退出和资源确认后交付结果，`publish` 可提前反馈超时/观察未确认而不释放容量。后续清理只影响运行诊断，不补写第二个 Output。取消由既有 Agent 逻辑及时收口，迟到结果被隔离。

观察失败会继续持有 owner 并请求清理。managed Worker panic 或启动错误无法取得资源确认时，域保留 quarantine 容量和互斥占位，不能伪造清理成功；该保守占位仅随进程执行域结束解除。正常退出的旧同步只读 Worker 保持原行为。应用退出请求关闭运行域准入并发送取消，不补造 TurnCancelled；硬退出由模块 Job 机制兜底。

## 安装与依赖

启动前校验、编码、限长及 helper 预检由模块唯一拥有。应用只检查自身超时选项，并按 `StartError` 映射结果：InvalidRequest/HelperUnavailable/NotStarted 完成一次失败并释放容量，Unconfirmed 保持 quarantine。消费者不再理解内部 JSON 上限。

CodebaseAgent 仅在 Windows 引用兄弟目录的独立 crate，显式 `default-features = false`；不合并 workspace，不引用 Codex。应用默认依赖图不含 MXC SDK；Windows dev-install 分别使用应用和模块锁文件构建应用与 helper，后者显式启用 `helper-backend`，全部产物/许可齐备后安装。

helper 位于应用可执行文件旁 `mxc/0.1.0/mxc-helper.exe`，附带许可、来源和两套依赖库存。定位只按 `current_exe`，不搜索 PATH、cwd 或源码树。helper 缺失明确失败。消费者锁文件闭包与独立 helper 不相同，见 `licenses/consumer-DEPENDENCIES.md`。

## 验证入口

在 CodebaseAgent 使用其可用 Cargo 缓存执行：

```powershell
cargo test --locked --offline --lib
cargo test --locked --offline --test tool_execution_lifecycle --test turn_cancellation --test parallel_tool_scheduling --test coordination_tools
```

真实受控测试需先构建本模块 `mxc-helper`、`mxc-fixture`，在 CodebaseAgent 以测试环境变量显式提供两个绝对路径：

```powershell
# MXC_TEST_HELPER / MXC_TEST_FIXTURE 仅被 integration test 读取。
cargo test --locked --offline --test restricted_execution_mxc -- --ignored --test-threads=1
```

测试经过真实 Agent、Worker、MXC、History 链路，检查参数环境、exit 1、运行超时与清理、一次 Call/Output。确定性替身另检验未确认清理仍占容量、Exclusive 拒绝、取消及时返回和迟到结果隔离。

安装验证使用 `scripts/dev-install.ps1 -InstallRoot <隔离目录> -NoPathUpdate`。将编译出的 integration-test exe 复制到该安装的 bin，设置测试开关 `MXC_TEST_USE_INSTALLED=1` 后，从其他 cwd 运行同一具名测试，可核对真实安装位置解析；该开关不进入生产适配。

## 收口边界

网络证据覆盖本机 IPv4/IPv6 loopback 及本机网卡监听器；HostLoopback 是宿主通信能力，不是仅 127/8 或 ::1。外部目的地、所有入站/DNS组合未全面覆盖。UNC/junction、创建后恢复前的精确父死竞态与非 Windows 执行未动态覆盖，不能据首轮结果承诺这些场景。PTY、后台服务、glob、卷根和隐式平台授权不在当前接口承诺内。

保持上述范围，不以补齐未选择的产品功能拖延本次剥离接入；相关需求出现时再开启对应切片。实际运行命令与结果见 `validation-2026-10-28.md`，当前完成情况见 STATUS。
