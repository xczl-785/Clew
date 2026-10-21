# 观测事件与诊断契约

本文拥有 Harness 观测事件的产生时机、作用域、顺序与安全边界。CLI/TUI 如何消费和呈现见[界面契约](INTERFACE_CONTRACT.md)，持久事实见[持久恢复契约](PERSISTENCE_CONTRACT.md)，应用日志机制见[日志契约](LOGGING_CONTRACT.md)。观测不能替代持久事实或控制执行。

## Minimal trace boundary

- Trace 描述 Agent 的执行过程，History 保存 Model 可见的对话事实；Trace 不回流给 Model。
- Thread recovery event 描述 `open` 在新 Agent 建立前实际执行的修复；它与带 Session/Turn 作用域的 Agent TraceRecord 分开建模，但可以由 `trace --resume` 投影到同一操作者 JSONL 流。
- Agent 发出的每条 TraceRecord 包含 Session 内单调递增的 `event_sequence`、ThreadId、SessionId、TurnId、可选 StepId 和一个 TraceEvent。`event_sequence` 表达顺序，生命周期 ID 只表达归属。
- Turn 开始、完成和 Turn 级失败不冒充某个 Step；模型请求/结果、Call、工具和 History 操作携带产生它们的 StepId。StepId 在每个 Turn 内从 1 重新开始。
- 最小确定性 Trace 覆盖 Turn 开始/结束、模型请求/结果及返回的工具批次数量、内部 CallId 分配及其 ProviderCallId 映射、Call 记录、工具开始/结束、Output 记录、上下文容量拒绝和 History 拒绝。
- 上下文容量超限时，Trace 记录 `ContextLimitReached { limit_bytes, actual_bytes }`，随后记录 `TurnFailed(ContextLimit)`；History 只保留此前真实发生的消息、Call 和 Output。
- 工具失败先记录为失败 Output，再继续请求 Model；Trace 中的 `ToolFinished(Failure)` 不等于 `TurnFailed`。
- `ModelFailed` 记录稳定错误分类，并在 Model 提供安全原因码时附带该原因；不得复制供应商原始响应或诊断正文。
- 核心 Trace 只在 Harness 生命周期和控制面状态发生变化时产生事件；不得为流式 token、SSE chunk、逐文件扫描或工具正文逐项产生审计事件。高频性能数据应由后续 metrics、采样日志或专用诊断通道承载。
- 自动压缩进入候选生成前记录 `CompactionStarted`；请求失败、空 replacement、无有效缩减、仍然超限、缺少 store 或 checkpoint 持久化失败记录带稳定低基数原因的 `CompactionFailed`。只有 checkpoint 已持久化且运行态 History 已替换后才记录 `CompactionSucceeded`，随后下一次 `ModelRequested` 表达同 Turn 继续采样。事件只包含计数、大小、原因和 checkpoint sequence，不包含摘要或 History 正文。
- `ContextTokensMeasured` 同时提供当前 token、输入容量、自动压缩阈值和 `estimated/hybrid` 来源，供界面显示容量百分比与接近阈值状态。界面可以保留最近测量并投影压缩中/失败状态，但不得读取 History 重新估算、修改阈值或发起压缩。
- 最小 Trace 不复制工具参数、工具正文或模型诊断。内存 TraceRecord 是当前运行事实，可由 CLI 投影为 JSONL；时间戳、外部日志后端和 Trace 持久化不属于 Harness 执行语义的事实来源。

- Agent 先把 TraceRecord 追加到当前 Turn 的内存 Trace，再按同一 EventSequence 交给进程内观察者。观察者只是实时投影；接收端关闭或渲染失败不得改变 Turn 结果、History、Thread 事实或 Trace 顺序。
- 等待阈值在计时器实际到达时立即产生 `ModelWaitThresholdReached`；它必须先于同一请求后续的成功、失败或期限终止事件，不能在模型返回后补记。该事件仍不表示 Provider 已失活。

## Parallel batch scheduling observations

工具批次使用现有 Thread/Session/Turn/Step 作用域标识；当前每个 Step 只有一个工具批次。每个 Call 进入调度队列时记录一次 `ToolQueued`，包含 1-based 批次位置、Shared/Exclusive 能力、当前批次并行上限和共享执行域容量。入队不意味着已阻塞，不用它推断实际等待时间或等待原因。

执行层成功接受工作后记录 `ToolAdmitted`，携带本批次在途调用数，再发布既有 `ToolStarted`。这表示 Harness 已接纳并派发工作，不是工作线程获得 CPU 的时间戳。在途数包含尚未被 Agent 接收结果的调用，不等于执行域的实际运行线程数。未启动取消和执行层拒绝均不得生成准入/启动事件。

`ToolFinished` 按 Agent 接受真实结果的顺序发布，`OutputRecorded` 按稳定 Call 顺序发布。前者不证明结果已经落盘。取消时继续使用 `ToolSkipped`/`ToolAborted` 分类，拒绝使用 `ToolRejected`；所有事件通过 call_id 关联入队能力与批次位置，不重复保存工具参数或正文。CLI JSON 和 TUI 时间线投影这些事件，Trace 不作为持久恢复输入，不回流 Model，也不进入 ask 的回答正文。

## 固定接入失败诊断

固定接入的失败采样默认追加一条安全诊断到`std::env::temp_dir()/CodebaseAgent/diagnostics/model-failures.jsonl`（Windows通常为`%TEMP%\CodebaseAgent\diagnostics\model-failures.jsonl`）。记录固定provider/protocol、History/Request/Send/Response阶段、时间、错误kind/reason、固定白名单拒绝码及有界安全facts；未知诊断只记`unmapped_diagnostic`，不保存原始错误、请求/响应、模型名、地址、认证、正文或思考。进程内串行追加，写失败不影响原结果；每次失败采样一行，Agent重试可产生多行，不改变Thread事实或重试语义。该观测用于当前故障取证，源码和静态检查不等同实际复现通过。
