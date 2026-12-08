# Turn Control Contract

本文规定当前 Turn 的取消、同一 Step 模型请求重试与压缩请求重试语义；核心实体、循环和跨领域终态见[行为契约总入口](BEHAVIOR_CONTRACT.md)。工具调用的重试仍须独立确认，不能从模型或压缩重试自动推导。

## Session tasks

- Agent 唯一拥有会话事实；Regular 与 Compact 通过同一任务生命周期分配 Turn、登记活动身份及提交成功、失败或取消终态。任务内部阶段不重复提交终态，持久失败保持 Session fail-stop。
- Regular 包含普通用户问题、显式输入与协作邮箱唤醒。自动压缩仍是 Regular 内部阶段，成功后继续原 Turn，不产生独立压缩任务。
- 显式模型压缩是独立 Compact Turn，不受自动触发阈值限制；它不创建普通用户消息、工具 Call 或助手最终回答。无可压缩对话时返回明确的 NothingToCompact，不请求模型或提交 checkpoint。
- Compact 不接受 Steer，不消费未记录邮箱消息来构造压缩输入。拒绝携带任务类型，且仍先校验目标 Turn 身份；暂时不可插话、身份错误和重复输入不能混为同一重发条件。
- Compact 复用既有候选校验、重试、期限、Skills/World State、协作输入保留和checkpoint提交规则。成功后结束压缩任务；失败保留既有事实，checkpoint成功后取消仍保留摘要。重新打开只恢复持久事实，不续做旧压缩请求。
- 同一 Agent 不并行运行两个任务；暂不提供自动替换活动任务的入口。客户端排队、反馈和取消补救见[界面契约](INTERFACE_CONTRACT.md)。

## Running input — practice 0006 M0.5

- 可 Steer 的执行入口以带非空提交身份且有正文或有效图片的输入启动；协作邮箱也可无初始用户正文唤醒普通任务。现有单问题入口保持兼容，未配置协作邮箱时不接受 Steer，配置邮箱时保留其受管输入语义。正常 TUI 是否开放由 STATUS 管理，不因库入口存在就宣称客户端完整可用。
- 输入句柄绑定单个 Agent 实例，严格 Steer 校验该实例内的预期 Turn。无活动 Turn、身份不匹配、不可 Steer 分别拒绝，不启动或投给另一个 Turn。同一 Turn 重复提交身份明确拒绝；相同正文使用不同身份可以是两次合法输入。
- 活动检查、身份检查、去重与入队在同一短临界区完成；关闭准入使用同一边界。接收成功只承诺运行时接受，不是持久化或模型已读证明。句柄不拥有 History，只有执行循环消费并提交事实。
- 初始输入先进行第一次采样；后续输入在完整模型/工具阶段后的边界按接收顺序消费，先记录再准备新请求。已发请求及同一 Step 的重试快照不被后来输入改写。Steer 不取消工具、不重放 Call。纯图和图文使用同一条准入与记录链路；图片只准入当前实际工作模型支持的常规 Turn，初始和追加图片合计守住每轮上限，不接受一部分内容或转投下一轮。
- 可 Steer Turn 的完整助手消息可以先提交，再因待输入继续同一 Turn；正常循环和外层均复查待输入。极晚接受的输入可以在关闭准入后仅记录，不保证在原 Turn 再次采样。记录回执与实际请求捕获分别证明记录和模型可见性。
- 正常完成及可记录的失败收尾先关闭准入并保存剩余输入；取消丢弃尚未记录的运行时待输入，由客户端保留未获记录确认的副本，按其后续提交契约协调。已记录事实不回滚，持久化失败继续 Session fail-stop；未完成持久化不得发出记录成功回执。
- 运行结束、错误退出或执行 Future 被丢弃后，旧活动准入均失效；没有活动输入因句柄继续存活而被投给下一 Turn。客户端 Queue、拒绝补救和中断后再提交不属于严格 Steer 本身。

## Turn cancellation

- 取消属于当前 Turn 的控制请求，由 Agent 决定停止点和终态。取消不是模型失败、请求期限超时或进程崩溃；TUI 用 `Esc` 请求取消，即使工具正在执行也须能送达。运行中 `Ctrl+C` 退出 TUI，不伪造 `TurnCancelled`；持久 Thread 中尚未提交终态的 Turn 在下次打开时按中断恢复规则处理。请求取消后不启动新的模型、压缩或工具尝试，退避等待也须响应取消。
- 在模型或压缩请求等待期间，Agent 停止本地等待并丢弃尚未接受的响应；不承诺远端 Provider 已停止工作。若压缩 checkpoint 已成功持久化，它继续作为事实保留；未提交的候选摘要不得进入 History。
- 执行中的工具调用须能响应取消，不得因为底层操作迟迟不返回而无限期占住当前 Turn。若已取得真实结果，则按原 CallId 持久化真实成功或失败 Output；若调用已中止、但底层执行或结果无法确认，则提交明确的“调用中止、执行结果未确认”错误 Output，不得宣称底层工具已终止，也不得以后到结果覆盖它。中止后仍可能运行的只读工作必须被隔离和持续管理，占用有限的执行容量，不得继续修改该 Turn 的事实。
- 一个批次中尚未启动的 Call 各自得到明确的“因取消而跳过”错误 Output；它不同于已启动调用的中止结果，也不同于崩溃恢复的 `CallOutcomeUnknown`。每个 Call 只提交一个最终 Output，之后提交独立的 `TurnCancelled` 终态，不再发起下一 Step。
- 已经持久化的 User、Call、Output 和 checkpoint 不回滚；取消不生成助手最终回答。已取消 Turn 的事实继续进入后续 Session 的模型 History，界面明确显示取消终态。
- 取消与模型响应、工具完成或提交同时发生时，以 Agent 接受并持久化事实的边界为准：边界之前观察到取消则不接受新模型响应或启动新动作；若已取得工具真实结果则不得改称未执行；已经提交的事实不能撤销。持久化任一步失败时，现有 Session fail-stop 规则优先，恢复按持久日志判断 `Interrupted` 与结果未知，不伪造 `TurnCancelled`。
- 在取消终态成功提交后，同一 Session 可以接收新的 Turn，不等待被隔离的遗留只读工作退出。遗留工作仍占用受限容量；容量耗尽时，新的工具调用须及时产生与该 Call 配对的稳定错误 Output，不得无限等待、越过上限启动执行或把容量不足伪装成工具结果未知。强制终止进程仍按中断恢复语义处理，不是协作式取消。

### Parallel batch cancellation — practice 0005

取消作用于整个当前 Turn，不只针对最后完成的工具。Agent 观察到取消后停止新的模型、压缩和工具尝试。B 完成与取消之间若已补位 C，C 是运行中调用；若先观察到取消，C 不得启动。

Agent 收口整个批次时：已接受的真实成功或失败结果原样保留，即使尚在内存等待有序提交；对运行中调用先检查已经可取得的真实结果，无法确认结果时提交 CallAbortedResultUnconfirmed；未启动调用提交 CallSkippedDueToCancellation。每个 Call 只有一个最终 Output，按原批次顺序提交后再提交 TurnCancelled。重复取消、观察者失败或迟到结果不能覆盖或重复这些事实。

TurnCancelled 成功提交后，同一 Session 可以接收用户的新问题，由新 Turn 请求模型；被取消的 Turn 不再请求模型。普通未取消的批次则在全部结果提交后进入同一 Turn 的下一 Step，不等待用户新问题。持久化失败仍优先触发 Session fail-stop，不能宣告取消已完成。

### Cancellation acceptance scenarios

1. 模型等待或压缩等待中请求取消：Turn 以 `TurnCancelled` 结束，没有新 Call、最终回答或无效 checkpoint；取消与请求期限失败可区分。
2. 两个 Call 已成批持久化，第一个工具运行中请求取消：若第一个已完成，保留真实 Output；若其调用被中止且底层结果无法确认，记录明确的中止/未确认 Output，晚到结果不得改写；第二个仅有“因取消跳过”错误 Output，随后是 `TurnCancelled`。第二个工具未执行、模型未再次采样；取消不因第一个工具无限等待。
3. 取消终态或跳过 Output 持久化失败：Session 拒绝新 Turn；新 Session 恢复仅据已持久事实修复缺失结果，不把未提交的取消当成已完成。
4. 已取消 Thread 重新打开：恢复保留取消终态和全部已提交事实，不重复执行工具或追加 `CallOutcomeUnknown`；仍在旧进程中的遗留执行不作为可恢复运行对象。
5. 第一个 Turn 取消后，其已中止的只读工具仍未退出：第二个 Turn 可以开始；遗留工作不得向旧 Turn 追加晚到 Output。达到执行容量上限时，新工具调用明确失败，不排队无限等待，也不自动重试旧 Call。

## Model request retry

[World State](WORLD_STATE_CONTRACT.md)在新Step准备时采集；同一Step所有尝试复用同一已冻结请求，不因重试重新观察或重复追加状态。已接纳状态不会因随后HTTP失败或取消而回滚；接纳前取消及持久失败的边界由该契约规定。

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

## Compaction request retry

- 压缩请求复用 Agent 显式配置的 `ModelRetryPolicy`、`ModelRequestTiming` 和模型错误分类。每次自动压缩独立开始计时，所有尝试与退避共用一个总期限；不与前后 Step 共享已经消耗的时长。生产入口最多尝试 3 次，退避为 1 秒、2 秒，总期限 300 秒；未配置重试策略时只尝试一次。
- `ModelCompactor` 保留结构化 `ModelError`，每次基于同一请求快照生成无工具的压缩请求；只有速率限制和明确临时性的传输／服务端故障可重试。返回工具调用、空摘要、无有效缩减、缩减后仍超限、未分类的 Compactor 失败均不触发重试。摘要事实正确性及语义纠错不属于本切片。
- 重试边界在第一个候选摘要返回时结束。候选校验、checkpoint 提交、History 替换均在该边界之外，失败不能触发重新请求摘要。每个容量检查点只接受一个有效 replacement，最多提交一个 checkpoint；不重放工具，不增加 Step 或每次尝试的持久事实。
- 请求和退避期间响应取消，不接受尚未交付的结果。Agent 在候选返回后、以及校验通过且开始持久化前检查取消；已观察到取消则丢弃候选。开始同步 checkpoint 提交后，先处理写入结果：成功则同步运行态 History，之后取消 Turn；失败则 Session fail-stop，不伪造正常取消，不重发请求，必须重新打开 Thread 按持久日志恢复。恢复不自动续做旧尝试；新 Turn 仍可按正常规则触发压缩。
- 一次压缩产生一次 `CompactionStarted`。尝试序号、错误类别、退避时长及一次等待阈值只进入压缩专属低敏感 Trace，不包含摘要和底层诊断。总期限到期以 `CompactionError::DeadlineExceeded` 结束，Trace 原因为 `RequestDeadlineExceeded`；取消仍是独立终态。其他失败及恢复遵循[持久恢复契约](PERSISTENCE_CONTRACT.md)。

### Compaction retry acceptance scenarios

1. 前两次临时失败、第三次成功：请求相同，工具只执行一次，checkpoint 只提交一次，继续原 Turn。
2. 永久／未分类错误和无效候选不重试；可重试错误耗尽后保留最后一次错误；总期限覆盖退避及全部尝试，不随重试延长。
3. 退避、后续请求或候选校验时取消：没有新 checkpoint；checkpoint 成功后取消：保留摘要，不开始下一 Step。
4. checkpoint 写入失败：不重新采样，旧运行态 History 未被摘要替换，当前 Session 拒绝新 Turn；重新打开后按持久事实恢复，并可开始新 Turn。

## Model response normalization

Model adapter 只有在完整响应通过所属协议校验后，才向 Agent 交付回答或保持供应商顺序的工具批次；正文预览不构成接受或工具执行许可。Chat、Responses 及 SIWC 的准入、过程正文和思考策略由[模型协议契约](MODEL_PROTOCOL_CONTRACT.md)统一规定，助手状态的原子提交与续接由[持久恢复契约](PERSISTENCE_CONTRACT.md)规定。本契约只拥有请求尝试与取消边界，不另设厂商思考开关或响应解析规则。
