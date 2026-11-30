# CBA 应用宿主和 TUI 重构：本地交付证据

分支 `feature/cba-ui-separation`，起点 `b3fa107193709ef8acef09b51a032c02820866ef`。按[渐进计划](../practice/cba-ui-separation-plan.md)从同一进程、同一个生产 TUI 收口。不改持久格式，不安装、不合并或推送；不新增 GUI、服务、IPC、后台任务或 CLI 选项。

| 阶段 | 变更与回退点 |
| --- | --- |
| R0 | `800c7af`：以实际 CLI 子进程、目录、伪模型、恢复、取消和审批等 74 项现有与新增靶标定基线。新测试将两轮完成事实与两种 CLI 拼法的完整 ID 恢复串起来，不要求真人终端。 |
| R1 | `70c9a90`：抽出启动、受管会话装配和停机；真实 CLI、目录及双轮恢复验证 37 项通过。 |
| R2 | `2d7281c`：宿主端口拥有唯一 Agent 和 Turn future，不另起采样 task；内容流搬入应用层，保留已有顺序和预览语义。 |
| R3 | `044f0bf`：窄端口接收转向、取消和审批动作。Esc 保留前景路由及真实 Ask 保护；提交审批仍由原 broker 决定。R2/R3 各运行 TUI 513 项通过、11 项既有忽略。 |
| R4 | 快照从新会话的零水位一次取出，首轮开始后不可再取。测试专用无终端消费者与既有 TUI 状态投影使用相同会话端口，验证实时回答提交先于完成、历史与实时消息各一次、两种消费者的会话归属和持久事实相同。另用等待模型证明丢弃运行 future 不伪造取消；打开持久线程显示中断。两项通过。 |

- 实际 macOS PTY：默认入口 Ctrl+Q、显式 `tui --repo` Ctrl+C 均在空白 UI 退出码 0、恢复备用屏幕，不分配对话。不含带真实模型的活动终端体验，不含 Windows 真机。
- 完整套件编译的两处旧例子错误单独修正：`f4d64de`、`761b39f`。两处只维护 walkthrough 显示既有的事件与历史枚举，不改变核心。
- 有序事实仍使用原同步无界通道；预览状态可合并、批次公平，不等于有界事实容量。不能简单丢事实，也不能让同步观察者等待同一个协作轮询客户端。现有单消费者生命周期不支持中途订阅、重连、滞后恢复或跨会话的持久游标。本轮只验证零水位交接，当时原计划的事实容量／溢出项未验证，原始验收口径保留在此。
- 未获取或使用用户凭据，不发送真实模型请求；不以模拟证明真实 provider、平台与交互可用性。

## 全套与脏基线

- Rust/Cargo 1.93.1，macOS。用正式 registry 补齐锁定依赖后离线验证，不修改 lockfile。
- `cargo test --offline --locked --workspace --no-fail-fast` 共报告 1,672 通过、17 失败、21 忽略。独立归档 `b3fa107` 同机 `--lib --bin codebase-agent --tests --no-fail-fast` 复现其中相同 16 个具名失败：12 个 SIWC 测试返回 `UnsupportedPlatform`、技能 watcher 超时、配置路径 fixture、Mac 受限命令注入和 Mac 命令权限集成。不能将这些范围称为通过。
- 第 17 个在本轮是 `steer_recovery::committed_answer_survives_failed_and_cancelled_turns`；归档基线的另一个恢复测试出现同样的瞬时 `ThreadAlreadyActive`，两者都没有修改核心或测试逻辑。在本轮串行重跑 `--test steer_recovery --test recovery_tool_display -- --test-threads=1`：5 项全过。记录为锁相关不稳定项，不能当作原全套全绿。
- `cargo fmt --all -- --check`、`git diff --check` 通过。空白入口、应用端口、恢复与终端交互的证据分别保留，不叠加统计。


## 后续范围裁定

用户随后确认当前 TUI 不设消费者事实队列硬上限；该项从本轮门禁移除，不改变上述历史测试数据或把全量回归记为通过。真正的 Codex 双段传输对齐另列为 [App Server 客户端与传输](../DEFERRED.md#app-server-客户端与传输)：UI 分离之后、首个跨进程 GUI 接入之前，另行授权；本次只更新文档。
