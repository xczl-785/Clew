# 观测事件与诊断契约

本文拥有 Harness 观测事件的产生时机、作用域、顺序与安全边界。CLI/TUI 如何消费和呈现见[界面契约](INTERFACE_CONTRACT.md)，持久事实见[持久恢复契约](PERSISTENCE_CONTRACT.md)，应用日志机制见[日志规则](../../capabilities/local-diagnostics.md#行为规则)。观测不能替代持久事实或控制执行。

## Minimal trace boundary

- Trace 描述 Agent 的执行过程，History 保存 Model 可见的对话事实；Trace 不回流给 Model。
- Thread recovery event 描述 `open` 在新 Agent 建立前实际执行的修复；它与带 Session/Turn 作用域的 Agent TraceRecord 分开建模，由恢复界面在新 Session 事件前展示。
- Agent 发出的每条 TraceRecord 包含 Session 内单调递增的 `event_sequence`、ThreadId、SessionId、TurnId、可选 StepId 和一个 TraceEvent。`event_sequence` 表达顺序，生命周期 ID 只表达归属。
- Turn 开始、完成和 Turn 级失败不冒充某个 Step；模型请求/结果、Call、工具和 History 操作携带产生它们的 StepId。StepId 在每个 Turn 内从 1 重新开始。
- 最小确定性 Trace 覆盖 Turn 开始/结束、模型请求/结果及返回的工具批次数量、内部 CallId 分配及其 ProviderCallId 映射、Call 记录、工具开始/结束、Output 记录、上下文容量拒绝和 History 拒绝。
- 上下文容量超限时，Trace 记录 `ContextLimitReached { limit_bytes, actual_bytes }`，随后记录 `TurnFailed(ContextLimit)`；History 只保留此前真实发生的消息、Call 和 Output。
- 工具失败先记录为失败 Output，再继续请求 Model；Trace 中的 `ToolFinished(Failure)` 不等于 `TurnFailed`。
- `ModelFailed` 记录稳定错误分类，并在 Model 提供安全原因码时附带该原因；不得复制供应商原始响应或诊断正文。
- 核心 Trace 只在 Harness 生命周期和控制面状态发生变化时产生事件；不得为流式 token、SSE chunk、逐文件扫描或工具正文逐项产生审计事件。高频性能数据应由后续 metrics、采样日志或专用诊断通道承载。
- 自动压缩进入候选生成前记录 `CompactionStarted`；请求失败、空 replacement、无有效缩减、仍然超限、缺少 store 或 checkpoint 持久化失败记录带稳定低基数原因的 `CompactionFailed`。只有 checkpoint 已持久化且运行态 History 已替换后才记录 `CompactionSucceeded`，随后下一次 `ModelRequested` 表达同 Turn 继续采样。事件只包含计数、大小、原因和 checkpoint sequence，不包含摘要或 History 正文。
- `ContextTokensMeasured` 同时提供当前 token、输入容量、自动压缩阈值和 `estimated/hybrid` 来源，供界面显示容量百分比与接近阈值状态。界面可以保留最近测量并投影压缩中/失败状态，但不得读取 History 重新估算、修改阈值或发起压缩。
- `ModelUsageMeasured { model, input_tokens, cached_input_tokens, cache_write_input_tokens, output_tokens }` 是低频率的模型结果观测，对每次普通模型请求已报告的用量独立产生一次，不依赖响应规范化或自然完成；失败终态和重试尝试实报用量各记一次，未报告则不产生。自动和手动压缩的消耗不产生该普通观测；缩窗旧模型的既有观测保持不变。压缩摘要进入后续上下文，由后续普通请求实测。`cached_input_tokens = None`或`cache_write_input_tokens = None`表示供应方未报告该缓存分项，`Some(0)`表示明确报告为零；两者不得合并为同一事实。展示口径为`uncachedInput = input - cacheRead - cacheWrite`（下限0）、`billedInput = uncachedInput + cacheRead + cacheWrite`、命中率`= cacheRead / billedInput`；缺失cacheWrite按0参与计费输入，缺失cacheRead显示未报告。`/usage`的会话聚合只统计主线程（`（主线程）`），子Agent用量独立且不并入。Trace事件仍只进入当前进程内存且不重放；其原始用量先作为独立Thread计量元数据成功提交，再发布实时观察。恢复通过统计快照提供累计和最近样本，不伪造历史Trace；计量及统计都不进入模型可见History。持久失败沿现有Thread失败规则停止Session，不改变模型重试或响应规范化的接受条件。
- `compaction_usage_recorded` 单独保留普通自动/手动摘要请求的实际报告，包括候选随后被拒、检查点未安装的情况。记录接受的尝试、实际摘要模型（生产配置的服务/模型标识）、触发步骤或手动用途、当时目标请求的字节、容量、配置阈值和估算。限额判定用的 `admission_input_token_estimate` 可受前次普通采样影响；`local_input_token_estimate` 是本地编码估算，两者都不是供应方实际用量。轮前缩窗沿用 `downshift_usage_recorded` 并携带同类上下文；摘要消耗来自旧模型，另记旧模型容量与触发的目标容量。只有协议实际提供的消耗才写，不对无回执的失败、停止或未报告缓存猜数；重试成功不重复计算同一次摘要调用。不改普通采样锚、触发阈值、现有 `/usage` 展示或缩窗累计口径。
- 安装后，第一个已计量的普通请求在现有用量记录附 `after_compaction.checkpoint_sequence` 和本地输入估计；若先收到无整份 usage 的可接受响应，则以 `post_compaction_usage_unreported` 消耗关联，后续请求不会冒充首份回报。检查点用自身序号标识；有摘要消耗时，可用检查点的 `compacted_through_sequence` 核对紧邻的摘要账。摘要请求自己的用量不会成为压后实测。恢复不重放请求，不把从未安装的摘要绑定成检查点，不将计量暴露给模型。
- 最小 Trace 不复制工具参数、工具正文或模型诊断。内存 TraceRecord 是当前运行事实，由界面和测试消费；独立 CLI JSONL Trace 输出入口已退役。时间戳、外部日志后端和 Trace 持久化不属于 Harness 执行语义的事实来源。

- Agent 先把 TraceRecord 追加到当前 Turn 的内存 Trace，再按同一 EventSequence 交给进程内观察者。观察者只是实时投影；接收端关闭或渲染失败不得改变 Turn 结果、History、Thread 事实或 Trace 顺序。
- 等待阈值在计时器实际到达时立即产生 `ModelWaitThresholdReached`；它必须先于同一请求后续的成功、失败或期限终止事件，不能在模型返回后补记。该事件仍不表示 Provider 已失活。

## Parallel batch scheduling observations

工具批次使用现有 Thread/Session/Turn/Step 作用域标识；当前每个 Step 只有一个工具批次。每个 Call 进入调度队列时记录一次 `ToolQueued`，包含 1-based 批次位置、Shared/Exclusive 能力、当前批次并行上限和共享普通执行容量；未配置对应值为空，不记录推导数字。入队不意味着已阻塞，不用它推断实际等待时间或等待原因。

执行层成功接受工作后记录 `ToolAdmitted`，携带本批次在途调用数，再发布既有 `ToolStarted`。这表示 Harness 已接纳并派发工作，不是工作线程获得 CPU 的时间戳。在途数包含尚未被 Agent 接收结果的调用，不等于执行域的实际运行线程数。未启动取消和执行层拒绝均不得生成准入/启动事件。

`ToolFinished` 按 Agent 接受真实结果的顺序发布，`OutputRecorded` 按稳定 Call 顺序发布。前者不证明结果已经落盘。取消时继续使用 `ToolSkipped`/`ToolAborted` 分类，拒绝使用 `ToolRejected`；所有事件通过 call_id 关联入队能力与批次位置，不重复保存工具参数或正文。TUI 时间线投影这些事件，Trace 不作为持久恢复输入，不回流 Model，也不进入最终回答正文。

## 模型失败与本地日志

模型失败通过既有 Trace 和应用本地日志表达安全分类，不再写独立的临时目录 `model-failures.jsonl`。日志的字段准入、存储、过滤和故障隔离由[日志规则](../../capabilities/local-diagnostics.md#行为规则)统一规定，实际诊断覆盖见[本地诊断能力](../../capabilities/local-diagnostics.md)，定位方法见[日志使用](../guides/LOGGING.md)。协议诊断不能改变响应接受、重试或 Thread 事实；没有记录具体原因时不得根据宽泛错误码推定根因。
