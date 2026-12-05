# 工具调用、后台命令与容量：验收证据

## 目标与边界

普通开发任务不必点名工具或端口。已确认启动的续接命令不会挡住 Agent 接着读、改、验证同一个项目；原会话仍可取增量输出、请求 Stop、观察实际回收。默认普通工具按 Step 的 Shared/Exclusive 调度，没有通用数字上限，也不因父子共享监管而共用默认普通槽。显式配置沿用其保护；后台命令保留记录、子会话数量及外部服务额度仍按各自的所有者和规则执行。

这不是跨 Agent 文件事务。分工应避免同时修改同一文件；补丁冲突、已产生的磁盘副作用和需要复验的结果仍按原逻辑处理。没有新增加载审批、修改权限/沙箱、重做 PTY、自动重放命令、压缩或模型接入变更。

## 三段证据

1. **先改调用生命周期，保留旧 2 作对照。** 原基线 `aa76886` 上，同一 Mac Seatbelt 测试已真实启动随机回环 HTTP，活动期读文件、打补丁及同步 HTTP 验证却均返回 `ToolExecutionConflict`，而 Stop 正常。阶段一 `02f567f` 中同一测试通过：读改、HTTP 读回、跨会话 poll/stop 拒绝、同会话 Stop、关闭监听、冷开持久结果均通过。另证实未确认启动不释放普通准入、确认后原命令 ID 不变、原资源仍受监管。
2. **去普通默认数字与父子默认小池。** `b589b15` 中 8 个 Shared Worker 实际重叠，Exclusive 队首仍是屏障，Output 保持 Call 排序。不同 Thread 的两个 Agent 可以同时工作，同 Thread 的遗留 Exclusive 仍参与互斥。只设 `execution_capacity:1` 不再被暗含的 2 拒绝，同批 Worker 动态补位；显式容量耗尽和取消未回收仍有准确回执，协调工具不拿普通 Worker 槽。配置和示例均不隐式补 2。旧文档实际已有数值时按显式配置处理，不迁移、不改用户文件。
3. **整合回归。** 在同一候选中验证无配置和显式旧 2 两种真实 Mac Seatbelt 回环。模型 fixture 给的是普通改页目标，没有用户指定工具、端口或启动步骤；测试本身控制模型响应，因此不代表真实模型的自主选择。通过 Rust 库 657、应用 877（19 个已有忽略；二进制套件串行避免原有临时时戳碰撞）、集成 49（含真实 app-server STDIO 12），及阶段二的调度邻接 35、配置 27。Rust all-targets、桌面 TS、桌面 shell 58 均通过；桌面 shell 不等同原生 GUI。

阶段三的无窗口 Mac arm64 合成任务重复 8/8。端到端耗时中位 0.27 秒，范围 0.25–0.70 秒；首次发出 Stop 意图到模型回读已持久化的真实回收，样本中位 39 毫秒、范围 19–41 毫秒；测试进程峰值 RSS 中位 19.08 MiB（不汇总子进程）。每次回读确认回收且端口关闭；这不是 Windows、压力生产指标或旧版速度对比。

## 复验入口

- `cargo test --locked -p codebase-agent --test background_command_development_loop --test run_command_macos`：Mac Seatbelt 真进程及回环。
- `cargo test --locked -p codebase-agent --test parallel_tool_scheduling --test coordination_tools --test turn_cancellation --test app_server_stdio`：默认/显式能力边界、持久顺序、取消、应用真实 stdio。
- `cargo test --locked -p codebase-agent --lib command_sessions`：启动等待、命令身份、输出保留和回收。
- Windows 待验：从独立测试配置省略两个 `tools` 字段；只给普通项目目标、无需点工具，在预览仍运行时读、改、验，检查实际输出、停止后端口关闭。显式旧配置对照应仍有相应上限；原生 MXC 开发测试 `cargo test --locked -p codebase-agent --test run_command native_long_command_continuation_stop_and_incremental_output -- --ignored` 需按[权限指南](../../guides/permission-command-checklist.md)提供对应的 `MXC_TEST_HELPER`。

此次不在用户 Mac 开窗，不宣称 Mac 原生 GUI、Windows 原生或真实供应商模型已通过。
