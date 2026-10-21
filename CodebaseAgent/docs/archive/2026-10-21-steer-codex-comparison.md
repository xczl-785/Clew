# M0.5 收尾：与 Codex 的机制对照

日期：2026-10-21。本地实现基线为 `5916265`，文档交付至 `a988b79`；只读核对 Codex `a0498ebc7`。此前 `cf8380ebf` 对照保留历史意义，本次按新版本拆分后的源码重新核对。本文为版本化学习快照，不替代当前 STATUS 或行为契约。

对照后的决定与交付：用户明确要求第二项差异直接修正，已在 `8f238dc` 改为多条普通 Steer 合并一次新提交、单条保持身份，来源关联仅保留在客户端。26 项定向测试通过（steering 18、pending_inputs 8），覆盖合并、部分/迟到确认、Queue 隔离、失败与二次取消恢复；未运行全库测试。第一项显式 Deferred，并要求引入或调整自动压缩及其他 Task 时启用检查；第三项保留为持久化故障恢复候选，现有 fail-stop 契约不变。用户安排稍后自行试用，不以此阻塞文档收尾；不声称合并重提已获体验验收。

原 M0.5 交付已获体验验收和理解确认。源码对照阶段只更新文档；随后用户授权了上述客户端修改。全程未修改 Codex。

## 相同主干与真实差异

| 观察点 | Codex | CodebaseAgent | 判断 |
| --- | --- | --- | --- |
| 空闲发送与 Queue | 正常发送启动 Turn；就绪且空闲时 Queue 也可立即提交；启动等待与活动执行另有门控 | 首条进入对话的 Submitting 状态；启动期间后续输入排队；空闲 F7 启动正常提交 | 主干一致；Codex 另有远端、恢复、图像准备等门控 |
| Steer 准入 | 核心验证活动执行、预期 Turn、任务类型等，成功后进入 pending；严格 steer 不负责启动 | 绑定执行实例与 Turn 的 handle 严格准入；无活动 Turn 时由客户端安排后续启动 | 核心职责一致，接口与所有权结构简化 |
| 接纳与模型读取 | 接纳先入 pending；执行循环在安全边界取出并记录，后续请求才可能读取 | 同样区分接纳、记录、模型读取；不改写已发出的请求快照 | 一致 |
| 结束竞争 | 主循环和 RegularTask 检查 pending；最终任务收尾仍可记录极晚输入，不再采样 | 结束收口可记录极晚接纳输入，不承诺再次采样 | 一致；不是本地独有的简化 |
| 不可 Steer 的拒绝 | TUI 将 ActiveTurnNotSteerable 放入 rejected_steers_queue，后续优先派发 | 保留拒绝项，空闲时可 Ctrl+U 恢复，不自动当作下一问发送 | 行为不同：客户端补救策略 |
| 取消后的未确认 Steer | 特定中断分支把普通 pending 消息合并成一次新提交；带回复信封的输入另行保留 | 原基线逐条串行重提；8f238dc 改为先处理回执，再将剩余多个普通 Steer 合并重提 | 原差异已按用户决定修正；不扩展成回复信封支持 |
| 用户记录事件的持久化承诺 | 当前用户记录路径先更新 History、尝试 rollout 追加，再发 item 事件；追加失败在该层记错并返回 false，没有等价的 Session fail-stop 传播 | 持久写入成功后才加入 History 并发成功回执；底层 flush + sync_data，失败则 Session fail-stop | 契约不同；不能把两个事件当成相同磁盘落盘保证 |
| 消息关联 | client_id 关联；对缺少 ID 的旧服务端仍有内容比较回退 | 新提交要求非空身份；同文不同 ID 仍是不同消息 | 兼容范围不同；不据此推断 Codex 全局幂等保证 |
| 工作过程展示 | 使用自己的 history cell、活动项与流式显示体系 | 逻辑工作组拆为多个显示段，保持共享折叠；Steer 插入相应时间线 | 本地展示选择，并非逐项复刻 Codex |

## 三个容易误解的场景

1. 输入已经接纳，不表示模型已经读到。两边都可能在最后收尾时只记录输入。完整回答提交也不等于整个 Turn 已结束；收口前仍可能发现输入并继续。
2. 先发送 A、B，再按中断键：在 Codex 的普通 pending 自动重提分支中，A、B 可合并为一条后续输入；本地后续修改已采用该行为。已确认记录的消息不能再次重提；普通 Queue 取消恢复草稿，不混入合并。Codex 的回复信封和未触发自动重提的中断分支不能概括为“一律合并”。
3. Codex 的用户 item completed 与本地“持久写入成功回执”不能直接画等号。本次仅判断已读到的用户记录路径，不推断整个 Codex 持久系统的崩溃保证，也不据此宣称本地全面更可靠。双方的记录事件都不证明模型消费。

## 源码复查入口

以下路径相对 Codex 根目录，行号仅对应 `a0498ebc7`；以符号为主要定位依据。

| 路径 / 符号 | 证据 |
| --- | --- |
| `codex-rs/core/src/session/turn_input.rs`：`start_or_steer`、`steer`、`steer_input`（约 329、631、817） | 启动包装与严格准入分开；类型/Turn 检查与 pending 写入 |
| `codex-rs/core/src/session/turn.rs`（约 449–480、596–611） | 安全边界 drain；初始采样、压缩续接以及 follow-up 判断 |
| `codex-rs/core/src/tasks/regular.rs`（约 100–125）；`tasks/mod.rs::on_task_finished`（约 644–720） | RegularTask 继续检查与终态剩余输入记录；终态记录不再采样 |
| `codex-rs/tui/src/chatwidget/input_submission.rs`（约 474–520）；`input_flow.rs`（约 179、244、345） | 首条显示、启动中标记、空闲 Queue 和派发门控 |
| `codex-rs/tui/src/app/user_turn_submission.rs::try_submit_user_turn` | Missing 转 start；mismatch 重试一次；不可 Steer 转拒绝队列 |
| `codex-rs/tui/src/chatwidget/input_restore.rs`：`pop_next_queued_user_message`、`enqueue_rejected_steer`、`on_interrupted_turn` | 拒绝队列优先派发、中断后合并或恢复分支 |
| `codex-rs/tui/src/chatwidget/interaction.rs`（约 271–285） | 中断前设置 pending steers 自动重提标志 |
| `codex-rs/core/src/session/mod.rs`：`record_prepared_conversation_items`、`persist_rollout_items`、`record_user_prompt_and_emit_turn_item`（约 3639、4748、5256） | History、rollout 追加结果、item 事件与 materialization 的顺序 |
| `codex-rs/tui/src/chatwidget.rs::on_committed_user_message`（约 1330） | client_id 关联及旧服务端内容比较回退 |

本地责任映射、测试名称与证据见[交付记录](2026-10-21-steer-delivery-and-experience.md)及[架构](../architecture/ARCHITECTURE.md)。Codex 为源码静态对照，未运行其构建或测试；本地后续运行的 26 项定向测试不覆盖原交付全部小修限制。

## 对后续 Subagent 的含义

严格准入、输入身份、记录回执和执行边界可复用。拒绝后自动排队、取消后合并或逐条重提属于客户端策略，不能未经设计直接迁移成 Agent 协作语义。触发消息带有执行义务，而记录回执不保证采样，因此未来协调层仍须处理与收口竞争的执行接续；这一点不会因参考 Codex 而自动消失。

## 同日追问补充：背景、Esc 与写入恢复

- 不可插话的真实背景是独立 Review、Compact 任务：核心按 TaskKind 拒绝，CompactTask 实现明确调用手动压缩路径。由此可推断，专用任务需要保持自己的输入目标和完成边界，普通用户请求应等待它结束；这是从结构推断的理由，不是上游作者的直接说明。后续本地手动压缩、专用审查及任何不可插话执行模式都可能涉及，不限 Subagent；触发条件已写入 STATUS。普通 Turn 内自动压缩并不因此成为不可 Steer 的独立任务。
- 取消后合并的对象是 pending Steer，不是普通 Queue。纯 Queue 的 Esc 路径恢复到输入框；存在 pending Steer 时，特定 Esc 路径意在中断当前工作以立即执行插话，普通 Queue 此时仍留队等待。若中断收尾前 Steer 已被回执移除，则不重复重提，并恢复剩余队列。待确认窗口可能跨越模型请求或工具执行，不能假设只持续毫秒。
- 本地后续由 `PendingInputs::merge_cancelled_steers` 合并剩余普通 Steer；来源身份用于客户端关联，`finish_input_delivery` 在旧执行结束后安排一次新提交。失败或二次取消可恢复全文，不无限重发，不改变核心持久格式。迟到回执、Steer/Queue 混合及已记录消息不重提已有定向测试。
- 持久化补查到 `thread-store/src/local/live_writer.rs::durable_write`：AppendItems 在 record_canonical_items 后会等待 recorder.flush。因此不能把上文描述简化成“Codex 仅入后台队列就通知成功”。`rollout/src/recorder.rs` 的 writer 保存未写完部分，遇错关闭句柄、重新打开重试，后续 persist/flush 仍能重试；普通 I/O 错误不直接终结 writer。当前读取的文件路径使用 file.flush，未见本地实现所用的 sync_data 屏障，不混同两者的系统崩溃保证。
- 真正关键的区别是错误政策：Codex 用户记录的上层路径先有内存 History，写入尝试失败后记录错误，仍能继续发 item 事件；本地写入失败不发成功回执并 fail-stop。后台 writer 注释明确避免在调用线程执行阻塞 I/O，SQLite 投影注释明确其为可重建视图、不得领先规范 JSONL。由此可推断其设计兼顾执行连续性和存储恢复；不能仅归因于“快”，也不能声称上游承诺永不丢失。
