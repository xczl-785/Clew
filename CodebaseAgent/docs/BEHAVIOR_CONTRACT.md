# Behavior Contract

这份文档描述第一版 CodebaseAgent 必须满足的可观察行为。实现类型和第三方库可以变化，但不应在没有明确决定和测试更新的情况下改变这些语义。

按要处理的行为阅读，不必把全文当作线性流程：

- Turn 与模型控制：[核心实体](#core-entities)、[正常循环](#normal-turn-loop)、[不变量](#required-invariants)、[取消](#turn-cancellation)、[模型重试](#model-request-retry)。
- 持久事实与上下文：[恢复和压缩](#persistence-and-recovery)、[完成与失败](#completion-and-failure)。
- 仓库工具与安全：[工具](#repository-tools)、[仓库安全](#repository-safety-rules)。
- 对外视图与证据：[输入输出及交互](#system-boundary)、[错误呈现与 Trace](#error-presentation-boundary)、[基础验收场景](#acceptance-scenarios)。

这里规定应保持的行为；[能力索引](capabilities/README.md)描述当前实现和回归证据，[STATUS](STATUS.md)决定正在推进的切片。

## System boundary

### Input

```text
RepositoryRoot：用户明确指定的本地代码库根目录
Question：需要通过代码证据回答的问题
```

### Output

一份包含以下内容的回答：

- 直接结论；
- 支持结论的仓库相对路径和行号；
- 必要的调用或数据流说明；
- 被排除的常见误判；
- 仍然未知或仅能推断的部分。

### User and operator views

- `ask` 命令接收 RepositoryRoot 和 Question，只输出最终回答或面向用户的稳定错误；不得混入 TraceEvent、底层诊断或工具正文。
- `trace` 命令使用相同的执行契约，只输出操作者可见的结构化恢复事件、Agent TraceEvent 和结束状态；不得回显问题正文、工具正文、最终回答或底层模型诊断。
- 两种视图都只能消费 store 已报告的实际恢复动作、Agent 已产生的结果和 Trace，不得自行推断修复动作或实现另一套生命周期与工具循环。
- 当前不持久化 Trace；两个命令分别启动一次独立的真实 Provider 运行。Thread 领域事实可以跨进程恢复，`trace --resume` 会先展示本次 `open` 实际执行的恢复动作，再展示新 Session 的 Agent Trace，但不会重放旧 Session 的 Trace。
- 正常 `ask` 和 `trace` 运行只组装真实 Provider；当前唯一 CLI Provider 是 DeepSeek，未指定 `--provider` 时也选择 DeepSeek。确定性 Model 替身只用于测试，不是可选产品 Provider。

### Local observability interaction surface

恢复已有 Thread 时，Agent 可以在新 Turn 开始前提供当前 model-visible History 的只读界面投影，并使用当前 Model adapter 对完整请求重新估算上下文。投影必须显式区分 checkpoint 替代的旧上下文和当前 Session；界面不得自行解析持久化日志、暴露 checkpoint 摘要正文或把 checkpoint 前原文表示为当前模型可见内容。

恢复界面的 Conversation 可以把 Thread 的完整持久事实投影成一条连续、可向上滚动的时间线，但该时间线不是 Model History。checkpoint 必须在原始事件顺序中显示为明确分割线；其前消息仍可供人查看，但不得重新进入模型上下文。未完成的 AssistantMessage、TurnFailed、Interrupted 与 `CallOutcomeUnknown` 必须带状态显示，不能伪装成已交付回答、成功工具结果或自动重试。

- `tui` 使用与 `ask`、`trace` 相同的 Agent、Repository Binding、Provider 和 Thread 恢复契约；它不得实现另一套生命周期、History 或工具循环。
- 一个 `tui` 进程只持有一个 Session，并在前一 Turn 到达终态后顺序接受下一问题。Turn 运行期间输入区不可提交新问题；`Esc` 可请求协作式取消，进程强制终止仍按崩溃恢复处理。
- `tui --repo <root>` 创建临时 Thread；持久场景继续先用 `thread create`，再由 `tui --resume <thread.jsonl>` 打开。恢复必须创建新 Session，并在新 Turn 事件之前展示恢复后的模型可见 History 条目数、新 SessionId 和本次实际发生的恢复动作；不把旧对话正文复制成当前 Session 对话。
- Agent 先把 TraceRecord 追加到当前 Turn 的内存 Trace，再按同一 EventSequence 交给进程内观察者。观察者只是实时投影；接收端关闭或渲染失败不得改变 Turn 结果、History、Thread 事实或 Trace 顺序。
- 等待阈值在计时器实际到达时立即产生 `ModelWaitThresholdReached`；它必须先于同一请求后续的成功、失败或期限终止事件，不能在模型返回后补记。该事件仍不表示 Provider 已失活。
- 对话区可以显示当前 Session 中的用户问题、最终回答和稳定用户错误；控制时间线只显示低敏感 Trace 与恢复动作。工具参数和有界 Output 可以由本地详情投影按显式展开显示，但不得因此写入核心 Trace、持久 Thread 之外的新事实源或底层诊断。
- 对话区是默认阅读视口，不要求先离开输入区取得焦点：输入区保持焦点时，即使 Turn 正在运行，`PageUp`/`PageDown` 仍按实际视口高度翻阅；`Ctrl+Home`/`Ctrl+End` 全局跳转首尾。视口位于底部时随新增内容继续跟随；用户向上阅读后保持当前位置，直到主动回到底部。鼠标滚轮按指针所在的 Conversation、Timeline 或 Local detail 区域路由，不改变 Agent 生命周期或事实状态。
- 正常退出只在没有运行中 Turn 时提供。TUI 不提供 Provider token 流、编辑器或 Shell；取消不改变自动压缩的事实所有权，TUI 只投影 Agent 已发布的状态。

### Managed TUI conversation shell

- 无参数启动以规范化后的当前目录作为 Repository Binding，先进入空白 TUI；空白退出不创建 Thread，也不要求 Provider 凭据。
- 应用外壳在平台本地应用数据目录中按 Repository Binding 管理 JSONL Thread，状态不得写入绑定仓库；目录不可用时稳定失败，不回退到仓库内。
- `/sessions`、`/session`、`/list`、`/resume`、`/continue` 只打开当前 workspace 的会话列表；`/new`、`/clear` 进入新的空白态。这些本地命令不进入模型 History。
- 托管 TUI 输入以 `/` 开头时展示按前缀筛选的本地命令候选；方向键只改变候选选择，确认候选只填入命令，完整命令的提交才执行，补全操作本身不创建 Turn。
- 新空白态只在首个普通问题提交前校验 Provider 并创建持久 Thread。会话切换只在 idle 时发生：先结束旧 TUI 并释放旧 store 锁，再恢复目标 Thread，且必须生成新的 SessionId。
- 会话删除需要二次确认；当前活跃 Thread 和其他进程实际持锁的 Thread 必须拒绝删除。损坏日志作为不可恢复条目隔离显示，但可在取得独占协调锁后确认删除。

## Core entities

- **Thread**：一次可持续、后续可恢复的代码库研究身份。
- **Session**：Thread 在当前进程中的运行体，持有 Repository Binding、模型和工具服务。
- **Turn**：一个用户问题从开始到完成、失败或取消的执行边界。
- **Step**：Turn 内一次模型采样使用的稳定请求快照。
- **ModelRequest**：某个 Step 实际交给 Model 的上下文投影，由稳定 Agent instructions、当前完整 History 和当前 ToolSpec 组成；它不是另一份持久 History。
- **FunctionCallBatch**：一次模型响应中按 Provider 顺序产生的非空 FunctionCall 集合，在 History 中对应一条助手工具调用消息。
- **FunctionCall**：批次内一个结构化工具意图；同时保存 Agent 分配的内部 `call_id` 和模型适配器提供的 `provider_call_id`。
- **FunctionCallOutput**：工具执行、拒绝或失败后返回的结构化结果。
- **Repository Binding**：当前 Session 允许读取的规范化仓库根目录和访问上限。

ThreadId 和 SessionId 由创建或恢复相应生命周期的上层提供，并且不得为空；这里的“上层”是创建 Agent 的 composition root 或后续生命周期管理器，不是用户、Model 或远程 Provider。Agent 校验并持有这两个身份，在 Session 内生成单调递增的 TurnId，在每个 Turn 内从 1 开始生成 StepId。CallId 继续由 Agent 在 Session 运行范围内生成。任何单独 ID 都不被解释为全局事件顺序。

## Normal turn loop

```text
接收问题并创建 Turn
  ↓
组装当前 Step 的 ModelRequest 快照
  ↓
组装 Agent instructions、历史和工具说明
  ↓
请求 Model
  ├─ 最终回答且无待处理调用 → 完成 Turn
  └─ 一个或多个 FunctionCall
       ↓
     为整个批次分配 CallId，并原子记录批次
       ↓
     按批次顺序调度 Registry 查找与工具校验
       ↓
     Handler 在 Repository Binding 内执行
       ↓
     记录对应 Output
       ↓
     开始下一 Step
```

## Required invariants

1. 一个用户问题启动一个 Turn；一个 Turn 可以有多个 Step。
2. 每个 Step 使用稳定的 Agent instructions、模型设置、工具视图和 Repository Binding；instructions 不写入 History，由 Model adapter 映射为供应商 system message。
3. 同一模型响应中的 FunctionCall 必须保持为一个有序批次；整个批次成功写入 History 后，才可执行其中任何工具。
4. FunctionCallOutput 必须通过 `call_id` 配回原调用。
5. 内部 `call_id` 由 Agent 在接受工具意图后、记录 Call 前生成；History 只校验和保存该身份，工具不生成或改写它。
6. `provider_call_id` 由 Model adapter 提供并保存在 Call 中，只用于无损重建供应商协议关联；它不替代内部 `call_id`，也不被假定为跨 Step 或 Session 唯一。
7. 未知工具、参数错误、文件不存在和读取拒绝不会触发未定义外部动作。
8. 非致命工具失败作为 Output 进入下一 Step，使模型有机会修正。
9. 所有文件访问只能落在规范化后的 RepositoryRoot 内。
10. 所有工具结果必须受文件大小、行数、匹配数和输出长度硬上限约束。
11. 最终代码事实应来自本 Turn 获得的仓库证据；不得把未验证的实现、调用关系或配置说成事实。关键结论尽可能引用相对文件路径和行号，证据不足时明确说明无法确认，但不强制固定回答层级或逐句引用格式。
12. 模型只返回最终回答且没有待处理调用时，Turn 结束但 Thread 仍然存在。
13. Session 关闭不会删除已经记录的 Thread 事实，也不会假装旧文件句柄和异步任务可以恢复。
14. Turn 不设置模型请求次数或工具调用总次数门禁。模型提出合法工具批次时继续执行和回传，模型只返回最终回答时完成；StepId 和 CallId 只表达执行事实，不承担次数预算。每次模型请求前仍检查当前上下文容量。
15. Agent 还必须配置正数 `max_parallel_tool_calls`。当前实现只接受 `1` 并严格按 Provider 顺序串行执行；该字段是未来调度能力的显式边界，不表示已经支持大于 1 的并行执行。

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

### Model retry acceptance scenarios

1. 同一 Step 前两次遇到可重试故障、第三次成功：三次请求内容相同，仅有一次 `ModelRequested` 和一次被接受的响应；Trace 显示失败尝试、等待与新尝试，不产生每次尝试的 Thread 事实。
2. 非临时错误立即失败；临时错误耗尽三次后以最后一次错误失败；总期限在尝试或退避中到期则以 `DeadlineExceeded` 失败，均不启动额外 Step 或工具。
3. 退避或后续尝试中请求取消：不再启动新尝试，不接受晚到响应，Turn 以取消终态收尾。
4. 完整响应已被接受，但 Call 批次持久化失败：Session 按一致性失败停止，不重新发送模型请求，也不执行 Call。

## Persistence and recovery

以下内容是已经接受的稳定行为语义。当前实现证据和验证入口由 [Capability Index](capabilities/README.md) 路由，不能用能力文档反向改写本契约：

- 持久 Thread 日志是恢复的事实来源；Session 中的 History 是从持久事实重建的模型可见运行态，ModelRequest 仍是每个 Step 的请求投影。三者不得合并为同一个所有者。
- 恢复已有 Thread 必须创建新的 Session。若旧 Session 仍持有该 Thread 的独占写锁，恢复返回 `ThreadAlreadyActive`；连接仍在运行的 Session 不属于当前范围。
- `TurnCompleted` 是成功 Turn 的提交标记，`TurnFailed` 是正常失败的终态标记。两者都不存在的旧 Turn 才记为 `Interrupted`；已持久化的未提交 AssistantMessage 留在事实日志和审计视图中，但不进入新的模型 History。
- 已持久化的 UserMessage、完整 FunctionCall 与真实 FunctionCallOutput 继续作为历史事实使用。只有 Call、没有 Output 时，不自动重新执行工具；恢复者持久化幂等的 `CallOutcomeUnknown`，并在模型投影中生成同一 Call 的错误 Output，明确结果未知且不可作为仓库证据。
- Thread 日志使用独立、单调递增的记录序号表达跨 Session 顺序。SessionId、TurnId、StepId 保持生命周期归属；持久 Call 引用必须包含 Session 作用域，不能假设 CallId 或 ProviderCallId 跨 Session 唯一。
- 持久化内容是领域事实和恢复元数据，不是原样复制的 TraceRecord、ModelRequest 或 Provider 请求。恢复使用当前 Session 的 instructions、ToolSpec、Provider 和运行时对象；旧文件句柄、网络请求、异步任务和内存实例一律不恢复。
- 每个持久事件独占一条 JSONL 记录。恢复只可忽略文件末尾被中断写入的不完整记录；中间损坏、未知 schema、顺序倒退或非法引用必须稳定失败，不得跳过后继续。
- Repository Binding 描述随 Thread 持久化。恢复时路径不存在、不可读或规范化后不再指向已绑定目标，必须在模型和工具运行前失败；不得自动搜索、猜测或静默改绑仓库。
- 恢复修复必须幂等：重复恢复不能重复写入 Interrupted、CallOutcomeUnknown 或等价修复记录。新 Session 建立后，只有收到新的用户问题才创建新 Turn；只读查看不创建 Session 或 Turn。
- 恢复入口必须报告本次实际执行的低敏感修复动作，至少区分残缺尾部修剪、CallOutcomeUnknown 记录和 Interrupted 记录。报告不是持久事实源，不回流给 Model；`trace --resume` 在当前运行的 Agent TraceEvent 之前投影这些动作，`ask --resume` 不显示它们。
- Thread 日志永久保留全量事实。每个 Step 在调用 Provider 前，以完整供应商无关 `ModelRequest`（instructions、History 投影和 ToolSpec）的规范 JSON UTF-8 字节数做容量判断；限制由 composition root 通过 `AgentLimits` 显式提供，不冒充供应商 tokenizer 或精确 token window。超限时 UserMessage 已作为事实持久化，但不得记录 `ModelRequested` 或调用 Model；Agent 记录 `ContextLimitReached`，持久化 `TurnFailed(context_limit)`，并返回带限制值和实际值的稳定失败。
- compaction checkpoint 包含其直接覆盖的最后一个 Thread 记录序号和一份可独立替代此前模型上下文的完整摘要，摘要不得为空，覆盖序号必须紧邻 checkpoint。显式 checkpoint 在 Turn 外追加；自动 checkpoint 可以在工具 Output 已持久化、下一 Step 尚未采样时追加。恢复仍校验此前全量日志，然后用最近有效 checkpoint 的摘要加其后事实重建 History；若进程在活跃 Turn checkpoint 后崩溃，只修复 checkpoint 后的悬空事实，不重新执行已被 replacement history 覆盖的工具。旧日志不删除，摘要不伪装为 UserMessage 或 AssistantMessage。
- 自动压缩只在当前 Turn 已完成至少一个 Step、模型返回工具调用而需要下一 Step，且下一次完整 ModelRequest 达到配置 token 阈值时运行。Compactor 使用当前 instructions 和完整 History，追加内置压缩 prompt，并以空 ToolSpec 请求独立的真实 Model 实例；只接受最终文本作为 replacement。Agent 验证摘要非空、请求确实缩减且不超过输入 token 容量及字节安全上限，然后先持久化 checkpoint、再替换运行态 History，并在原 Turn 中采样下一 Step。生产 composition root 当前使用 1M token window、64 Ki token 输出预留和 800K token 自动压缩阈值；这些是可替换模型 profile，不是 Agent 内置 DeepSeek 语义。
- 压缩请求失败、没有有效缩减、缩减后仍超过硬上限分别以稳定失败结束当前 Turn；既有 UserMessage、Call 和 Output 保留，不安装无效 checkpoint。第一轮每个容量检查点最多执行一次自动压缩，不进入无限压缩循环。
- 最小持久事件显式表达 ThreadCreated；Session 本身不作为可恢复对象写入持久日志，也不需要 SessionStarted/SessionEnded 领域事件。Turn、Call 和恢复事实可以携带产生它们的 SessionId 作为来源与局部 ID 作用域，但这只是事实归属，不代表旧 Session 仍然存在。恢复记录明确引用被中断的旧 Turn。
- UserMessage 必须在请求 Model 前持久化，FunctionCallBatch 必须在执行任何工具前持久化，FunctionCallOutput 必须在下一次模型请求前持久化，AssistantMessage 和 TurnCompleted 必须在向用户宣告成功前依次持久化。进程只能在已持久化事实的基础上推进副作用。

### Recovery acceptance scenarios

1. 完整 Turn 在进程退出后由新 Session 恢复，模型可见消息、Call/Output 顺序和仓库绑定保持一致，旧运行对象不复活。
2. Thread 写锁仍被旧 Session 持有时，第二个恢复者在读取模型或执行工具前收到 `ThreadAlreadyActive`。
3. 已持久化 Call、缺少 Output 时，首次恢复追加一次 CallOutcomeUnknown 和 Interrupted；再次恢复不重复追加，模型投影得到明确的未知结果错误 Output。
4. Output 已持久化但 Turn 没有终态时，真实 Output 保留、旧 Turn 标记 Interrupted，工具不重新执行。
5. AssistantMessage 已持久化但缺少 TurnCompleted 时，该消息可审计但不进入恢复后的模型 History，也不作为已交付回答显示。
6. TurnFailed 已持久化时，恢复不把它改写为 Interrupted；TurnCompleted 已持久化时，即使回答尚未来得及输出，恢复视图仍能识别成功结果。
7. 最后一条 JSONL 被截断时，恢复忽略该残缺尾部并按前一条完整事实处理；文件中部损坏、记录顺序倒退或引用不存在的 Call 时稳定失败。
8. Repository Binding 失效时，恢复在创建模型和工具运行前失败，不产生新的 Turn 事实。
9. 不同 Session 复用本地 CallId 时，持久引用和重建仍通过 Session 作用域正确配对，不发生跨 Session 冲突。
10. 当前模型投影超过配置容量时，UserMessage 与 `TurnFailed(context_limit)` 留在 Thread 全量日志中，但 Provider 未被调用；显式写入 checkpoint 后，新 Session 的模型投影只包含 checkpoint 摘要和其后事实，checkpoint 之前的事实仍可审计。
11. 持久 Thread 已绑定时，Call batch 与 Output 必须先成功持久化再进入进程内 History；任一 Thread 写入或同步失败后，当前 Session 不得继续接受新 Turn，必须通过重新打开 Thread 执行恢复。

## Repository tools

### `list_files`

列出某个相对目录下的有限文件集合，不递归。`path` 缺省为 `.`；`limit` 缺省为 200，允许模型指定 `1..=500`，超出范围返回 `InvalidArguments` 而不是静默修正。结果包含目录、实际返回数、limit、`truncated` 和按路径稳定排序的条目，并同时受 32 KiB 总输出上限约束。`offset` 是排除敏感条目后的零起始偏移，缺省为 0；截断时通过 `next_offset` 继续读取，未截断时为 null。下一偏移按实际返回数计算，包含因字节上限裁剪的情况。偏移超过结果范围返回空页。

### `find_files`

在 `path` 指定的相对目录内递归查找普通文件，不读取内容。`path` 缺省为 `.`；`query` 缺省为空，按仓库相对路径（使用 `/` 分隔）执行区分大小写的字面子串匹配，不是 glob 或正则；`extensions` 缺省为空，非空时再按扩展名过滤，规则与 `search_text` 一致。空条件用于列举指定范围内的文件。

按每层目录路径排序、深度优先遍历，结果不是全局路径排序。遍历中遇到的符号链接与特殊条目跳过，敏感目录不进入；显式起始目录仍由 RepositoryBinding 解析并复验。`skipped_entries` 只计本次已访问范围内的跳过项，不代表全仓库总数。工具不应用 `.gitignore` 或默认构建目录过滤。

`limit` 缺省为 200、范围为 `1..=500`；`offset` 缺省为 0，表示符合过滤条件的文件偏移。返回文件路径、实际数量、`truncated` 和 `next_offset`，最终 JSON 最多 32 KiB；路径按整项裁剪。达到一页数量后再发现一个匹配即可停止遍历，不为获取总数扫描余下仓库。该边界不限制无匹配扫描或单目录枚举的工作量。

两个发现工具的分页均无服务端快照：继续时保持相同目录及过滤条件，仓库不变时保证按顺序续读；仓库变化可能导致遗漏或重复，应从头查询。分页会重新枚举，深偏移不保证常数时间。截断后模型可缩小查询范围，也可用 `next_offset` 继续。

### `search_text`

在可选相对范围和扩展名过滤内递归执行区分大小写的字面文本搜索，返回按路径和行号稳定排序的相对路径、行号和短文本。最多返回 50 个匹配，每行文本最多 300 个字符，包含查询和范围等元数据在内的最终序列化输出最多 32 KiB；匹配或元数据因上限被裁剪时返回成功并标记 `truncated`。搜索不跟随目录符号链接；二进制、超过 1 MiB 和敏感文件被跳过并计数。

### `read_file`

读取一个相对文件路径的 1-based 闭区间，保留原始行号。`start_line` 和 `end_line` 必须显式提供且顺序合法；单次最多返回 200 行和 32 KiB，受上限截断时返回成功并标记 `truncated`。起始行超过文件末尾返回 `LineRangeOutOfBounds`；二进制、超过 1 MiB 或敏感文件分别返回稳定失败。

四个工具使用统一的稳定错误分类：`InvalidArguments`、`NotFound`、`NotAFile`、`NotADirectory`、`PathEscapesRepository`、`AccessDenied`、`BinaryFile`、`FileTooLarge`、`LineRangeOutOfBounds`、`Io` 和 `UnknownTool`。工具失败是可恢复 Output，不直接终止 Turn。

## Repository safety rules

- 创建 Repository Binding 时，RepositoryRoot 必须已存在且是目录；创建过程将其规范化为稳定的绝对根路径，否则 Session 不能开始仓库访问。
- 工具只接受相对路径；绝对路径和包含父目录分量 `..` 的路径在目标访问前直接拒绝。
- 输入路径先相对于已规范化的 RepositoryRoot 解析，再解析已有符号链接并复验最终路径仍位于根目录内。
- 最终目标仍在仓库内的符号链接允许访问；指向仓库外的符号链接返回稳定的 `PathEscapesRepository`，不得读取目标内容。
- 敏感路径规则同时检查调用方提供的相对路径和符号链接解析后的真实仓库相对路径；普通别名不得绕过 `.git/`、`.env*`、key/pem 等排除规则，命中时返回稳定的 `AccessDenied`。
- 通过词法边界检查、但仓库内目标不存在时返回稳定的 `NotFound`。
- 第一版拒绝二进制文件和超过上限的整文件读取。
- 工具不得读取 `.git/`、`.svn/`、`.hg/`、`.env`、`.env.*`、`*.pem`、`*.key` 或仓库规则明确排除的路径。直接读取返回 `AccessDenied`；目录列举和搜索跳过并报告数量。
- 被拒绝的读取要返回可理解的错误类型，不泄露目标内容。

第一版的路径安全保证假定另一个进程不会在“最终路径复验”和“实际打开”之间对抗性地替换路径组件。普通的仓库内容变化仍需正常处理，但针对恶意并发符号链接替换的 TOCTOU 防护不在 M1 范围内；若未来把目标仓库视为能主动配合攻击的主体，文件访问必须升级为基于受控目录句柄或 capability 的实现后，才能扩大该安全声明。

## Completion and failure

### Successful completion

模型提供最终回答，且没有尚未处理的 FunctionCall。

### Recoverable tool failure

工具不存在、参数错误、路径不存在、输出过大或访问被拒绝。这些结果记录为 Output，模型可以修正或说明限制。

### Turn failure

历史不一致、Output 找不到对应 Call、模型协议无法解析、上下文容量超限或不可恢复内部错误会结束 Turn 并保留可诊断状态。用户取消按实践 0004 的独立终态处理，不归类为普通失败。

Agent 不以固定模型请求数或工具调用数预设任务长度。正常结束依据模型返回最终回答且无待处理调用；容量或模型失败不伪装成任务完成。未配置自动 Compactor、首个 Step 已超限或自动压缩未被触发时，下一次完整 ModelRequest 超过硬门禁仍以 `ContextLimitExceeded { limit_bytes, actual_bytes }` 结束 Turn，不调用 Provider。

上下文控制使用显式 token profile：window 减去输出预留得到输入容量，达到自动压缩阈值时压缩，超过输入容量时在 Provider 调用前失败。最近一次成功请求的 Provider input usage 是权威锚点；其后新增 History 使用该 adapter 的完整请求估算差值补齐。没有锚点或 checkpoint 替换使旧基线失效时，对完整当前请求估算，并明确标记为 `estimated`。`ContextLimit` 仍对规范请求 JSON 施加独立的 16 MiB 字节安全门禁，但该门禁不冒充 token window。完整批次仍先原子记录，再按顺序执行；未取消时记录各调用真实 Output，取消时按实践 0004 的已完成、中止未确认或未启动跳过语义收尾。批次使上下文增长超限时，在下一次模型请求前终止，不丢弃或伪造已发生的结果。历史 Thread 中已有的 `model_request_limit`、`tool_call_limit` 失败事实仍可恢复，但新运行不再产生它们。

History 拒绝记录 Call 时，不得执行对应工具；History 拒绝记录已执行工具的 Output 时，不得继续请求 Model。两者都是 Harness 一致性失败，不得伪装成可恢复工具失败。

Model adapter 不自行重试；Agent 的显式策略按[模型请求重试](#model-request-retry)规则在同一 Step 内有界重发请求。连接超时和读取空闲超时属于 Model adapter 的传输策略；该 Step 的模型请求总期限属于 Agent 的执行预算，覆盖重试和退避。达到等待观察阈值只产生 TraceEvent，不代表 Provider 已失活；超过总期限以 `DeadlineExceeded` 结束 Turn，不伪装成正常回答。

DeepSeek 首版使用流式协议但只向 Agent 交付聚合后的 `ModelResponse`。最终文本原样返回；一个或多个工具调用转换为保持 Provider 顺序的 ToolCallBatch。批次中任一空工具身份、畸形 JSON 参数或重复 ProviderCallId，以及空响应或无终止事件，均属于 `InvalidResponse`，整个响应不产生工具动作。工具调用随附的文本不作为最终回答。thinking 必须显式关闭，直到 History 能完整保存并回传供应商要求的 reasoning 状态。

### Error presentation boundary

- Model adapter 将供应商或测试模型的原始失败规范化为稳定的模型错误分类。
- 对可安全区分的协议失败，Model adapter 同时提供低基数稳定原因码；当前包括空响应、缺失终止事件、不完整工具身份、畸形工具参数、同批重复 ProviderCallId 和 Provider 响应解析失败。原因码不得包含供应商原始正文。
- Agent 根据模型错误结束 Turn，并保留分类和诊断原因；不得把失败伪装成正常回答。
- Interface 将稳定错误分类转换为用户可理解的提示，不直接展示底层诊断内容。
- 底层诊断保留在 TurnError 供受控开发排查；核心 Trace 只接收稳定分类和安全原因码。面向用户的提示、操作者事件与原始诊断不能相互替代。

### Minimal trace boundary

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

## Acceptance scenarios

确定性 fixture 的文件树、问题、标准答案和正常事件剧本见 [fixture repositories](../tests/fixtures/repositories/README.md)。该文件提供测试输入，不取代本节的稳定验收语义。

1. 搜索候选、读取精确范围，并让关键结论尽可能带相对路径和行号。
2. 模型请求不存在路径，收到错误后修正。
3. 模型请求未知工具，Registry 拒绝且没有外部读取。
4. `../secret.txt`、仓库外绝对路径和符号链接逃逸均被阻止。
5. 搜索命中过多和文件过大时返回有界结果与截断信息。
6. Output 与 Call 使用相同的内部 `call_id`，ProviderCallId 作为独立协议身份保存在 Call 中，且顺序可审计。
7. fixture 缺少答案时，最终输出明确表示证据不足。
8. 相同 Harness 能处理 Rust 和 C++ 两种 fixture repository。
9. 模型显式失败时，Turn 返回稳定错误分类、保留诊断原因且不产生伪造回答。
10. `ask` 与 `trace` 对同一执行契约展示不同内容：前者看不到观测事件，后者看不到用户问题、工具正文和最终回答；确定性输出隔离由测试专用 Model 替身在进程内验证。
