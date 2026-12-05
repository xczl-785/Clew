# 工具调用、后台命令与容量：验收证据

## 目标与边界

普通开发任务不必点名工具或端口。已确认启动的续接命令不会挡住 Agent 接着读、改、验证同一个项目；原会话仍可取增量输出、请求 Stop、观察实际回收。默认普通工具按 Step 的 Shared/Exclusive 调度，没有通用数字上限，也不因父子共享监管而共用默认普通槽。显式配置沿用其保护；后台命令保留记录、子会话数量及外部服务额度仍按各自的所有者和规则执行。

这不是跨 Agent 文件事务。分工应避免同时修改同一文件；补丁冲突、已产生的磁盘副作用和需要复验的结果仍按原逻辑处理。没有新增加载审批、修改权限/沙箱、重做 PTY、自动重放命令、压缩或模型接入变更。

## 三段证据

1. **先改调用生命周期，保留旧 2 作对照。** 原基线 `aa76886` 上，同一 Mac Seatbelt 测试已真实启动随机回环 HTTP，活动期读文件、打补丁及同步 HTTP 验证却均返回 `ToolExecutionConflict`，而 Stop 正常。阶段一 `02f567f` 中同一测试通过：读改、HTTP 读回、跨会话 poll/stop 拒绝、同会话 Stop、关闭监听、冷开持久结果均通过。另证实未确认启动不释放普通准入、确认后原命令 ID 不变、原资源仍受监管。
2. **去普通默认数字与父子默认小池。** `b589b15` 中 8 个 Shared Worker 实际重叠，Exclusive 队首仍是屏障，Output 保持 Call 排序。不同 Thread 的两个 Agent 可以同时工作，同 Thread 的遗留 Exclusive 仍参与互斥。只设 `execution_capacity:1` 不再被暗含的 2 拒绝，同批 Worker 动态补位；显式容量耗尽和取消未回收仍有准确回执，协调工具不拿普通 Worker 槽。配置和示例均不隐式补 2。双 2 及旧版正常保存生成的 `2/null` 是可识别的历史默认形态；窄迁移与认定不了的配置边界见下文。
3. **整合回归。** 在同一候选中验证无配置和显式旧 2 两种真实 Mac Seatbelt 回环。模型 fixture 给的是普通改页目标，没有用户指定工具、端口或启动步骤；测试本身控制模型响应，因此不代表真实模型的自主选择。通过 Rust 库 657、应用 877（19 个已有忽略；二进制套件串行避免原有临时时戳碰撞）、集成 49（含真实 app-server STDIO 12），及阶段二的调度邻接 35、配置 27。Rust all-targets、桌面 TS、桌面 shell 58 均通过；桌面 shell 不等同原生 GUI。

阶段三的无窗口 Mac arm64 合成任务重复 8/8。端到端耗时中位 0.27 秒，范围 0.25–0.70 秒；首次发出 Stop 意图到模型回读已持久化的真实回收，样本中位 39 毫秒、范围 19–41 毫秒；测试进程峰值 RSS 中位 19.08 MiB（不汇总子进程）。每次回读确认回收且端口关闭；这不是 Windows、压力生产指标或旧版速度对比。

## 旧默认配置的一次性兼容迁移

- 入口是 `src/main.rs` 的真实管理运行时启动，桌面 app-server/STDIO 与 TUI 共用。普通配置读取、设置展示、`config path`、轮次权限读取都不启动迁移。
- 仅识别无 `tools.defaults_version` 的 `parallel_limit=2, execution_capacity=2`（旧示例）或 `parallel_limit=2, execution_capacity=null`（旧版保存的零配置形态）。仅有一个字段、任一显式非 2、混配、已标记、缺失／不合法、只读或受保护的配置不被自动改写。无法仅凭原文件判断历史双 2 是否有人有意选为相同数字。
- 更新只移除这对旧工具值并写入 `tools.defaults_version:1`。同文件原子提交，先以原字节写下 `config.json.bak`，再按既有锁、版本比对及同目录替换提交。备份或替换失败保留原配置；本次启动以实际读回为准。Unix 新临时文件与迁移备份按私密方式创建；Windows 先将来源 DACL 应用于独享的空临时文件，拿不到权限时不写数据。
- 已成功迁移、当前示例或新链路保存的标记配置可再显式设 2，不会被重迁。首条任务前若只保存其它设置，待迁旧工具段保持原样。内建 `config restore`（或设置内原有恢复）保留备份中的显式字段值并补版本标记；旧 `2/null` 不会恢复从前隐式推导的共享容量。以后按旧样式从零手写、去掉版本标记或手工复制未标记旧文件，仍按旧形态处理；想保留手写 2 时保留 `defaults_version:1`。旧版本 CBA 不识标记；回退旧程序应在单独配置中使用首次迁移生成的原字节备份，现行 `.bak` 也会按预期在后续显式保存或恢复时轮换。
- Mac 追加迁移验收：8 项专项单测，覆盖原字节私密备份、坏配置／备份失败／最终替换失败、CAS、首次运行前设置保存及 CLI/桌面显式恢复。6 项实际启动验收中，真实无窗 PTY TUI 和真实桌面 STDIO 处理同一合成配置；CLI/设置纯读，GUI 损坏配置恢复用新旧版本号对照，恢复后再启动不覆盖文件。连同桌面数据、CLI、调度和真实命令闭环共 88 项集成通过。Windows 原生 DACL 与替换未实测。
- 实现在 `src/config_store/migration.rs`，专测在同模块。未来确实结束迁移期时，启动恢复普通读，撤除该模块和其保存／恢复兼容钩子；已写入的字段仍要可读，除非另有配置格式迁移。不改调度器、写盘锁、目录服务或凭据。

## 复验入口

- `cargo test --locked -p codebase-agent --test background_command_development_loop --test run_command_macos`：Mac Seatbelt 真进程及回环。
- `cargo test --locked -p codebase-agent --test parallel_tool_scheduling --test coordination_tools --test turn_cancellation --test app_server_stdio`：默认/显式能力边界、持久顺序、取消、应用真实 stdio。
- `cargo test --locked -p codebase-agent --lib command_sessions`：启动等待、命令身份、输出保留和回收。
- `cargo test --locked -p codebase-agent --bin codebase-agent config_store::migration::tests`、`cargo test --locked -p codebase-agent --test legacy_tool_config_startup`：迁移的文件原子性、备份权限、只读不写、真实 TUI/桌面协议与恢复。
- Windows 待验：从独立测试配置省略两个 `tools` 字段；只给普通项目目标、无需点工具，在预览仍运行时读、改、验，检查实际输出、停止后端口关闭。显式旧配置对照应仍有相应上限；原生 MXC 开发测试 `cargo test --locked -p codebase-agent --test run_command native_long_command_continuation_stop_and_incremental_output -- --ignored` 需按[权限指南](../../guides/permission-command-checklist.md)提供对应的 `MXC_TEST_HELPER`。

此次不在用户 Mac 开窗，不宣称 Mac 原生 GUI、Windows 原生或真实供应商模型已通过。
