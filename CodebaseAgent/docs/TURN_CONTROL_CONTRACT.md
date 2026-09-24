# Turn Control Contract

本文规定当前 Turn 的取消与同一 Step 模型请求重试语义；核心实体、循环和跨领域终态见[行为契约总入口](BEHAVIOR_CONTRACT.md)。压缩请求和工具调用的重试只有在各自边界确认后才能加入，不能从模型重试自动推导。

## Turn cancellation

- 取消属于当前 Turn 的控制请求，由 Agent 决定停止点和终态。取消不是模型失败、请求期限超时或进程崩溃；TUI 用 `Esc` 请求取消，即使工具正在执行也须能送达。运行中 `Ctrl+C` 退出 TUI，不伪造 `TurnCancelled`；持久 Thread 中尚未提交终态的 Turn 在下次打开时按中断恢复规则处理。请求取消后不启动新的模型、压缩或工具尝试，退避等待也须响应取消。
- 在模型或压缩请求等待期间，Agent 停止本地等待并丢弃尚未接受的响应；不承诺远端 Provider 已停止工作。若压缩 checkpoint 已成功持久化，它继续作为事实保留；未提交的候选摘要不得进入 History。
- 执行中的工具调用须能响应取消，不得因为底层操作迟迟不返回而无限期占住当前 Turn。若已取得真实结果，则按原 CallId 持久化真实成功或失败 Output；若调用已中止、但底层执行或结果无法确认，则提交明确的“调用中止、执行结果未确认”错误 Output，不得宣称底层工具已终止，也不得以后到结果覆盖它。中止后仍可能运行的只读工作必须被隔离和持续管理，占用有限的执行容量，不得继续修改该 Turn 的事实。
- 一个批次中尚未启动的 Call 各自得到明确的“因取消而跳过”错误 Output；它不同于已启动调用的中止结果，也不同于崩溃恢复的 `CallOutcomeUnknown`。每个 Call 只提交一个最终 Output，之后提交独立的 `TurnCancelled` 终态，不再发起下一 Step。
- 已经持久化的 User、Call、Output 和 checkpoint 不回滚；取消不生成助手最终回答。已取消 Turn 的事实继续进入后续 Session 的模型 History，界面明确显示取消终态。
- 取消与模型响应、工具完成或提交同时发生时，以 Agent 接受并持久化事实的边界为准：边界之前观察到取消则不接受新模型响应或启动新动作；若已取得工具真实结果则不得改称未执行；已经提交的事实不能撤销。持久化任一步失败时，现有 Session fail-stop 规则优先，恢复按持久日志判断 `Interrupted` 与结果未知，不伪造 `TurnCancelled`。
- 在取消终态成功提交后，同一 Session 可以接收新的 Turn，不等待被隔离的遗留只读工作退出。遗留工作仍占用受限容量；容量耗尽时，新的工具调用须及时产生与该 Call 配对的稳定错误 Output，不得无限等待、越过上限启动执行或把容量不足伪装成工具结果未知。强制终止进程仍按中断恢复语义处理，不是协作式取消。

### Cancellation acceptance scenarios

1. 模型等待或压缩等待中请求取消：Turn 以 `TurnCancelled` 结束，没有新 Call、最终回答或无效 checkpoint；取消与请求期限失败可区分。
2. 两个 Call 已成批持久化，第一个工具运行中请求取消：若第一个已完成，保留真实 Output；若其调用被中止且底层结果无法确认，记录明确的中止/未确认 Output，晚到结果不得改写；第二个仅有“因取消跳过”错误 Output，随后是 `TurnCancelled`。第二个工具未执行、模型未再次采样；取消不因第一个工具无限等待。
3. 取消终态或跳过 Output 持久化失败：Session 拒绝新 Turn；新 Session 恢复仅据已持久事实修复缺失结果，不把未提交的取消当成已完成。
4. 已取消 Thread 重新打开：恢复保留取消终态和全部已提交事实，不重复执行工具或追加 `CallOutcomeUnknown`；仍在旧进程中的遗留执行不作为可恢复运行对象。
5. 第一个 Turn 取消后，其已中止的只读工具仍未退出：第二个 Turn 可以开始；遗留工作不得向旧 Turn 追加晚到 Output。达到执行容量上限时，新工具调用明确失败，不排队无限等待，也不自动重试旧 Call。

## Model request retry

- 重试只覆盖同一 Step 尚未交付完整 `ModelResponse` 的模型请求；Agent 复用同一份 `ModelRequest`，不追加 History、不分配新 Step，也不重放工具 Call。一次 `ModelRequested` 表示该 Step 的采样，尝试与退避仅进入低敏感 Trace，不成为 Thread 的独立持久事实。
- 仅速率限制、明确标记为临时性的服务端或传输故障可重试；认证、请求拒绝、协议或响应解析错误不重试。Agent 拥有策略，adapter 只分类错误。显式启用重试须同时配置总期限；运行入口每 Step 最多 3 次尝试，前两次失败后分别等待 1 秒、2 秒。未启用策略的 Model 保持单次尝试。
- 总期限从第一次尝试前开始，覆盖所有尝试和退避；等待观察阈值在整个 Step 内只触发一次。到期以 `DeadlineExceeded` 结束 Turn，不为下一次尝试重置计时。取消优先于尚未接受的结果和后续尝试，退避与正在等待的尝试均可中止本地等待；不保证远端请求已经停止。
- 完整响应一旦进入 Agent 的提交路径，就不得因随后 History、Thread 或其他本地提交失败而重发。重试可能使 Provider 收到重复请求并产生重复计费，不能解释为远端恰好执行一次。进程崩溃后的未完成 Turn 仍按持久事实恢复，不自动续做旧模型尝试或重放旧 Call。

Model adapter 不自行重试；Agent 的显式策略在同一 Step 内有界重发请求。连接超时和读取空闲超时属于 Model adapter 的传输策略；该 Step 的模型请求总期限属于 Agent 的执行预算，覆盖重试和退避。达到等待观察阈值只产生 TraceEvent，不代表 Provider 已失活；超过总期限以 `DeadlineExceeded` 结束 Turn，不伪装成正常回答。

### Model retry acceptance scenarios

1. 同一 Step 前两次遇到可重试故障、第三次成功：三次请求内容相同，仅有一次 `ModelRequested` 和一次被接受的响应；Trace 显示失败尝试、等待与新尝试，不产生每次尝试的 Thread 事实。
2. 非临时错误立即失败；临时错误耗尽三次后以最后一次错误失败；总期限在尝试或退避中到期则以 `DeadlineExceeded` 失败，均不启动额外 Step 或工具。
3. 退避或后续尝试中请求取消：不再启动新尝试，不接受晚到响应，Turn 以取消终态收尾。
4. 完整响应已被接受，但 Call 批次持久化失败：Session 按一致性失败停止，不重新发送模型请求，也不执行 Call。

## Model response normalization

DeepSeek 首版使用流式协议但只向 Agent 交付聚合后的 `ModelResponse`。最终文本原样返回；一个或多个工具调用转换为保持 Provider 顺序的 ToolCallBatch。批次中任一空工具身份、畸形 JSON 参数或重复 ProviderCallId，以及空响应或无终止事件，均属于 `InvalidResponse`，整个响应不产生工具动作。工具调用随附的文本不作为最终回答。thinking 必须显式关闭，直到 History 能完整保存并回传供应商要求的 reasoning 状态。
