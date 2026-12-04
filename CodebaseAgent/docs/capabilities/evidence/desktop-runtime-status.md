# 运行状态覆盖核对与 GUI 修复

2026-12-04，基线 `27bb17e`。从实际 Rust 生命周期向外核对，不以 TUI 为标准。此轮不改变 Agent 调度、投递、压缩触发或终态，不新增日志系统。

## 覆盖矩阵

| 阶段/并行状态 | Rust 权威与 stdio 投影 | Desktop 展示与退出 | TUI 展示与退出 | 本轮处置 |
| --- | --- | --- | --- | --- |
| 提交、准备会话 | 客户端启动承诺；Start accepted 只表接纳；TurnStarted、UserMessageRecorded 才是事实 | `v.busy` 准备；独立 pending input；真实 input_id 回执确认 | delivery.pending_inputs、begin_turn；匹配记录回执 | 保留，不把 RPC 接纳当记录/处理 |
| 下一轮 Queue、Steer | 严格 TurnInputHandle；TurnFinishing 封准入；记录不等于 sampled | Queue 单独列表；pending Steer 原位回执；turn_result 决定派发/暂停 | pending_inputs/steering 同契约 | 保留；状态 UI 不碰队列 |
| 普通采样、慢响应、重试退避/再次尝试 | `agent/model_sampling.rs`、`sample_model`；ModelRequested/WaitThresholdReached/RetryScheduled/RetryStarted → `model_*` Required 帧，StepId | 之前仅时间线底部 hint；现在复用输入栏单一状态槽；响应接纳/工具/终态退出。阈值在退避期间不覆盖“准备重试” | RunActivity Request/Retry；阈值保持“正在思考”或“等待重试” | GUI 修复；TUI 原测试明确此选择，非漏接 |
| 自动压缩、独立手动压缩 | `compact_context` 共用 Started/Wait/Retry/Success/Failed；手动另有 TaskKind::Compact | 之前仅 contextCompaction 小字，旧工具/思考 hint 残留且忽略压缩尝试；现在同槽替换，成功/失败是阶段，终态独立 | Request{compaction}/Retry{compaction}；成功/失败后 Processing | 补 GUI 与 stdio 压缩尝试数字 |
| 小模型续跑压缩 | `try_downshift_compaction` 同 CompactionStarted/Succeeded/Failed；当前独立 deadline 路径不发 retry/wait | 只显示实际“压缩上下文”，不伪造触发原因、百分比/重试 | 同压缩状态 | 复用投影；恢复持久快照不是正在压缩 |
| 工具排队/审查/执行/结束 | tool_batch 与 ToolInvocation/ToolOutput、ToolQueued/Started/Finished/Rejected/Skipped/Aborted | 原工具卡逐 CallId 更新；父状态只泛称工具阶段，不用某个失败推断整轮失败 | 同 CallId ToolNode；executing 集合与阶段区分 | 保留并行明细，不给每个 debug event 加提示 |
| 人工审批/自动审查 | ApprovalBroker 请求、失效、真实 receipt；独立审批 lane | 审批卡优先、阻断操作明确；同槽“等待审批”；撤回后返回真实活动 | 审批模态/工具节点独立，取消请求不代批准 | 保留；审批不是父任务失败 |
| 子任务/等待子方 | SubagentRuntime/CollaborationView 的真实驻留状态；父 wait_agent 仍是有结果的工具 | 子方列表/详情只读轮询；父工具卡显示 wait；不把子方运行当父方思考 | /agents 独立只读视图；父工具/状态继续 | 保留，不猜父方“等待所有子任务” |
| 响应提交/收尾 | ModelReturnedFinalAnswer → AssistantMessageCommitted；TurnFinishing；最后 task runner 提交终态 | 模型响应完成先“保存回复”；提交后回运行中/收尾；不把一条中间回答当整个 Turn 完成 | Processing committing；TurnFinishing 不另立状态，既有任务 runner 结束 | GUI 补明确短阶段；TUI 未发现同型丢事实 |
| 请求停止/取消、失败、完成 | interrupt RPC 验证准确 Turn 并设置令牌；Task runner TurnCancelled/Failed/Completed，再 turn_result | RPC 确认后“正在停止”，不提前“已停止”；终态清活动，既有结果/错误保留 | cancellation_requested 优先，真实终态结束 | GUI 补接受回执显示；迟到 ACK 不标记下一轮 |
| 切会话/断连/重连/迟到 | 每 connection 单写者与 Required seq；恢复只读持久事实，不恢复旧任务 | live map 按连接；关闭清 transient；新的 phase/terminal guard 只限制自己，不吞子方/投递；旧 session/turn/step 不复活状态 | 根 session/turn 过滤；ContentScope 另校验 step/attempt；terminal RunActivity 不再更新 | GUI 定向 race fixture |
| 计量/内部 debug | ModelUsageMeasured、ContextTokensMeasured、CallIdAllocated、HistoryRejected 等 | 用量/上下文/原错误投影，不逐条变成用户阶段 | 同样分开 | 不新增逐事件日志 UI |

## 第一处错误与修复边界

`app_server/server.rs::event_data` 已投影全部压缩事件名，但 `app_server/activity.rs::enrich_trace` 仅保留普通模型请求的 attempt/delay/threshold。`renderer/session.ts` 仅用压缩事件改上下文圆环，不替换 activityHint。最小反例：model_requested → compaction_started 后仍是 thinking；tools → compaction_started 后仍是 tools；compaction_retry_* 被直接忽略。

首次修复由 `compose-phase` 承接唯一当前状态，移除时间线重复 hint；不会改写/删除任何工作过程或消息历史。读旧记录时也能看见当前阶段。工具卡、审批、子方保留各自事实与身份。长状态在小容器省略并有完整 title，三语同一字段，不从模型正文猜测。

新 guard 仅作用于列明的阶段 Trace 和带源身份的终态。预览、输入回执、协作事件、未带 session 的 `turn_result` 仍遵守原 transport 协议，不借此扩张全事件过滤。普通请求按已有 StepId，压缩事件无 StepId/独立尝试 ID，不声称比权威顺序更精细的区分。停止状态只来自本连接准确 Turn 的已接纳 RPC，不代表底层工作已物理终止。

TUI 的 `request_retry_compaction_and_cancel_keep_authoritative_phase` 明确要求慢响应阈值不改写当前思考/退避，`RunActivity::transient_status` 在实际工具或正文展示时撤下泛状态。因此不把这些认定为缺陷，本轮不改 TUI。

## 验证

- Renderer 定向 30 项通过：新增用例先红，复现 thinking 未被 compaction 覆盖、错误会话 wait 改写当前状态、退避被 wait 覆盖；修复后同源/旧轮/旧 Step/终态/迟到停止 ACK 全绿。原投递与活动回归保留。
- Rust `app_server` 22 项通过；新压缩数字投影测试先得到空对象而失败，补充后通过。TUI `request_retry_compaction_and_cancel_keep_authoritative_phase` 通过，不改 TUI。
- 同 worktree `npm run sidecar` 重建匹配 Rust；真实 STDIO preflight 通过（审批 patch、单写锁、释放后恢复）；typecheck/build、cargo fmt、diff check 通过。
- 新真实 Mac Electron `desktop-runtime-status-check.mjs`：独立手动压缩、1s 等待阈值、真实 503→退避→第2次请求→成功、再次压缩中取消；1180/680、滚上历史状态仍在输入栏、无横向溢出/页面错误。独立 synthetic HOME/userData/本机临时端口，不连接用户模型。
- 原 `desktop-transcript-check.mjs` 通过：真实工具/审批/拒绝、两条同文插话、切会话再回来、阶段交接、工作过程折叠与重启。状态断言改为当前单槽，审批等待不再同时显示旧工具提示。
- 原 `desktop-context-check.mjs --dev` 7 组通过：真实自动压缩（Steer 触发下一采样前）、正确上下文计量、小窗与冷重开同ID。恢复本身不虚构正在压缩。
- 测试脚本和矩阵随代码提交。实施日志/截图在任务独立 QA 目录；过程中修正过新测试的 compaction streaming 识别、窄窗抽屉及等待真实终态，未借测试时序问题改生产控制逻辑。

Windows 原生、真实厂商账号/长对话、手动/自动以外的小模型 downshift 真实端到端与用户体验未实测。downshift 经代码事实确认走同压缩开始/终结事件，但没有额外 retry/wait，不能据本矩阵称该链本次已实跑。


## 后续：实时阶段回到会话末尾

在 ffbfed4 基线的真实 Mac Electron 和同一源码 Rust 中，受控模型等待时收到了真实 `model_requested`，但唯一“正在思考”仍在 composer。对话时间线无该阶段，不是 Rust 漏发。把同一投影移回可滚动尾部；最新视图可见，向上阅读、选择文字、会话内查找时不抢滚动。待工具/审批使用已有卡片；输入栏只保留未建连的“正在准备会话”。不重排用户输入、助手中间/最终回复或工作过程折叠。

### 哪些能出现在恢复历史

- `CompactionSucceeded` 在 `context_compaction.rs` 成功提交持久 checkpoint 后发出。带作用域的可靠 `compaction_succeeded` 新增一处实时“上下文已压缩”事实，不再并列显示短暂的“压缩完成，继续处理”。历史读到既有 `ThreadDisplayEntry::CompactionCheckpoint`，两者显示同一三语标签。已加载历史是发起运行前的基线；向前分页只读更早部分。释放/冷开时用历史替换 live，既不按文案去重，也不再记录一次。保持收到的顺序：常规任务先持久记录用户输入；小模型预采样压缩是**首次模型请求之前**，不是把 checkpoint 移到首条用户输入之前。
- “正在思考/等待/重试/正在压缩”等现场标签到终态全消失，不从历史重建。压缩失败或未实际压缩不产生成功 checkpoint；取消通常没有新 checkpoint，但不抹掉取消前已提交的 checkpoint。原持久工作过程、失败/取消与最终回答维持原展示，不扩大存储或猜测旧来没有的状态。
- TUI 同样消费真实的 `CompactionSucceeded`，带检查点编号形成工作过程节点（`tui.rs::observe_context`），恢复由 `CompactionBoundary` 重建。Desktop 用普通事实行，不显示调试序号。TUI 的 `RunActivity::transient_status` 在预览正文、实际工具执行或终态时撤下，等待阈值不覆盖当前思考/退避；Desktop 在还没有正文或工作预览时保留已投影的慢请求说明；一旦出现真实流式内容即收掉该普通请求提示。压缩、提交、收尾及停止不由普通预览改写。工具/审批仍用本身的卡片。布局与细节不强行一致，TUI 不改。

### 验证与边界

- Mac 真 Electron + 同源码 Rust，隔离 synthetic HOME/userData/回环 provider：思考与切离/切回、真实首段流式输出撤去等待提示、真实手动压缩、慢等待、真实 503 后退避和第二次尝试、继续读历史时不拉回、回到末尾时可见、1180/680、成功 checkpoint 只一条、释放并重开历史仍一条、后一次取消不追加。首次 RED 由真实思考出现在 composer 而非对话尾触发。
- 现有 transcript/自动压缩回归覆盖审批、工作过程折叠、真实两条同文插话、切会话/重启和自动压缩计量；定向 renderer 锁同轮中间回复、用户追问、检查点与最终回复保持顺序且不进工作折叠、旧作用域和迟到状态不复活。Rust 对手动压缩 no-op 和小模型续跑还有受控测试。
- 通用 Chromium 样机的窄窗审阅 Escape 断言在未改的同基线和候选均失败，早于运行阶段测试。此项未动；同源真实 Electron 的对话滚动和终态用例独立执行。
- Windows 原生、真实厂商账号、小模型换档的实际桌面视窗未实测。测试入口 `desktop/test/e2e/desktop-runtime-status-check.mjs`。未新增 Rust 调度、协议字段或持久事件。
