# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前教学、设计与实现工作的唯一过程状态入口 |
| State | `m4-ready-for-scenario-selection` |
| Truth sources | 协作闭环来自 `WORKFLOW.md`；稳定行为来自 `BEHAVIOR_CONTRACT.md`；模块责任来自 `ARCHITECTURE.md`；里程碑目标与顺序来自 `PRACTICE_PLAN.md` |
| Downstream target | 在真实仓库上验证最小 Harness 的迁移性、回答质量和具体瓶颈 |
| Current exit condition | 固定首个熟悉小型业务仓库、问题、预期证据与失败判据 |
| Post-exit disposition | 按小型业务仓库、大型 C++/混合仓库、Codex workspace 顺序执行压力测试 |

## Phase

`design / M4 real-repository validation`

M1 的确定性 Harness 基线和 M2 真实模型能力均已完成。M2.2 已实现供应商无关的最小代码理解 instructions，并完成真实 C++ 正常与证据不足验证。C2 Trace 暴露的上下文增长与工具预算压力继续作为 M3/M4 输入，不在 fixture 上过拟合。近期协作核对确认技术路线未偏离，但控制面设计一度从“学习者先表达”弱化为“Agent 给方案、学习者审批”；后续按 `WORKFLOW.md` 明确区分控制面、机械实现和混合切片。

## Current action

当前唯一推荐动作是：

> 为 M4.1 选择一个熟悉的小型业务仓库，并在运行前固定一个具体代码理解问题、预期证据、Trace 观察点和失败判据。

M2.2 不强制固定回答层级、逐句引用或“事实/推断/未知”模板，也不实现自然语言 verifier。History 是已发生事实，ModelRequest 是每个 Step 的模型可见投影；M3 已提供确定性容量失败与显式 checkpoint，但不自动生成或评判摘要。

步数预算是确定终止的最后保险，不是循环检测器。M1 不提供具有产品含义的通用默认值；每个 composition root 或测试必须根据场景显式配置。Token、工具数、墙钟时间、取消和主动循环检测属于独立预算或后续机制。

TraceEvent、TraceRecord、生命周期作用域和事件顺序属于 Harness 主线语义；内存记录与 CLI JSONL 是 M1 的验证载体。外部 TraceSink、文件/异步投递、OpenTelemetry 和投递失败策略属于可替换基础设施，当前没有第二个真实消费者，不作为 M1 门禁。

## M2 entry findings

- OpenAI 的 ChatGPT/Codex 账号登录不是独立应用调用 OpenAI API 的通用凭据；API key 和 API 计费需要单独建立。当前不读取或复用 Codex 的登录状态。
- 学习者已确认可以随时创建并使用 DeepSeek API key；DeepSeek 是首个真实 Provider。
- DeepSeek thinking mode 携带工具时要求后续请求完整回传供应商 `reasoning_content`。当前通用 History 不保存该内容；学习者已确认首版显式关闭 thinking，不引入 Model adapter 私有协议续接状态。
- `.env` 与 `.env.*` 已被忽略；尚未向仓库写入任何凭据或 Provider 配置。
- 学习者已确认使用 `genai` 作为传输和供应商协议库，从 `DEEPSEEK_API_KEY` 读取凭据，应用不写入、不回显 key，首版不自动重试。DeepSeek adapter 使用流式接口聚合最终文本或有序工具调用批次，并显式关闭 thinking。
- `genai` 会过滤 Provider SSE keepalive，但其底层 `reqwest` read timeout 仍由原始网络读取重置；当前可靠性不依赖把 keepalive 暴露给 Agent。

## Completed

- 确定项目是独立的通用代码库理解 Agent，而不是 Codex 专用工具。
- 建立六个模块的责任目录，以及集成测试和 fixture 目录。
- 建立 Mission、Behavior Contract、Architecture、Practice Plan 和 Codex Relationship 的文档边界。
- 将 Agent 启动入口收敛为 `AGENTS.md` 和本文件；设计、实现或接替工作再读取 `WORKFLOW.md`，其余文档按任务读取。
- 建立 Rust/C++ 两个确定性 fixture 的文件树、问题、预期证据和正常事件剧本候选。
- 确认 M0 的四个 fixture 场景与首个正常闭环；明确三步闭环不声称已读取 `Cargo.toml`。
- 重新审查 M1：确认其适合作为完整纵向里程碑，但不适合作为一次完成的首个学习与设计单元。
- 建立无第三方依赖的 Rust package，以及 Model 测试替身、Agent 和结构化模型失败的最小实现。
- 用两条确定性测试证明成功回答原样返回，以及模型失败被分类并保留诊断；完整 `cargo test` 与格式检查通过。
- 学习者完成 M1.1 走查：确认 Agent 是控制主体、Model 可替换、错误按层流转，并理解本地化文本属于 Interface。
- 实现 ScriptedTool、InMemoryHistory、ToolCallIntent、FunctionCall、FunctionCallOutput 和单次工具循环；完整测试与格式检查通过。
- 实现由 Agent 产生的最小确定性 TraceEvent 和可运行示例；覆盖正常闭环、工具失败继续、模型失败和 History 拒绝。
- 学习者完成 M1.2 走查并运行示例，确认 Call/Output、失败继续和 Trace 语义。
- 增加独立 ProviderCallId：确定性 Model 测试替身提供供应商身份，Agent 生成并绑定内部 CallId，History 保存映射；重复 ProviderCallId 不会复用内部 CallId。
- 实现 RepositoryBinding、RepositoryPath 和稳定 RepositoryError；聚焦测试覆盖有效/无效根目录、正常路径、绝对路径、`..`、不存在目标及根内外真实符号链接。
- 实现有界 `read_file`、`search_text`、`list_files` 和 ToolRegistry；固定敏感路径、二进制、大文件、数量与 32 KiB 输出边界。
- 在真实 Rust fixture 上跑通 `search_text -> read_file -> answer`，并增加输出互斥的 `ask` 与 JSONL `trace` 命令。
- 实现 ThreadId、SessionId、TurnId、StepId、EventSequence 和 TraceRecord；正常与失败路径证明 ID 表达归属、事件序号表达顺序。
- 完成 M1 可靠性门禁；将外部 Trace 投递明确归为后续基础设施，而不是当前 Harness 语义。
- 建立按已实现用户能力组织的 capability 文档入口，并接入项目文档阅读路径。
- 将 Model、Agent、CLI 和确定性测试迁移为异步调用边界，为真实网络 Model 做准备；迁移后的完整回归测试通过。
- 为三个仓库工具建立供应商无关 ToolSpec，并在每次模型请求中提供相同工具视图。
- 实现 DeepSeek `genai` adapter：映射 History、ProviderCallId、工具 Schema、流式最终文本和工具调用；畸形参数及空响应按协议错误拒绝。
- 增加 15 秒连接超时、300 秒读取空闲超时、30 秒等待阈值和 300 秒 Harness 请求期限；等待阈值与期限分别形成 Trace 和稳定错误分类。
- 增加 `ask|trace --provider deepseek [--model ...] --repo ...` 入口；凭据只从进程环境或被忽略的 `.env.local` 读取。
- 真实 DeepSeek Trace 已在 Rust fixture 上完成四个 Model Step、四个工具调用和最终回答；Step 2 的两个调用验证了 ToolCallBatch 原子记录、Provider 顺序串行执行及全部 Output 完成后再采样。
- 调整实践路线：当前必修主线止于 M4 真实仓库压力测试；取消、真正并行和 Subagent 改为学习相应 Codex 机制后再开启的未来研究候选。
- 实现 M2.2 最小上下文组装：ModelRequest 独立携带 Agent instructions、History 和 ToolSpec；DeepSeek 使用 Provider system channel；聚焦确定性测试通过。
- 真实 DeepSeek C++ 验证通过：C1 给出正确声明、定义和调用证据；C2 在实际搜索、读取后明确仓库缺少实现。C2 Trace 使用 6 个 Step、13 个工具调用，形成首个工具预算与上下文增长样本。
- M2.2 的实现、确定性测试和真实 C++ 验证已完成；此前过早记录为学习者已完成走查，现已重新打开上下文组装与 Codex 对照的学习复核。
- 完成 M2 协作方式核对：Provider/SDK 机械工作由 Agent 主导是合理分工；History、恢复、终止等控制面仍必须由学习者先表达设计，再由 Agent 对抗审查和落地。
- 修复 M2 后只读评测发现的两个 P1 契约漏洞：Repository Binding 会在符号链接规范化后复验敏感目标，三个仓库工具的最终序列化输出统一执行 32 KiB 后置条件；聚焦别名与超长 ASCII/UTF-8/JSON 转义查询回归通过。
- 将 ScriptedModel 从产品库、公开导出和 CLI composition root 中移除；正常 `ask`/`trace` 只使用 DeepSeek，等价确定性 Model 替身保留在 `tests/support/` 作为离线回归设施。
- 学习者完成 M2.2 上下文组装复核：确认 History 是模型可见事实，ModelRequest 是每个 Step 的投影，instructions 与 ToolSpec 是当前控制和能力输入；当前 InMemoryHistory 是 Session 运行态而非 Codex rollout 等持久事实源。
- 接受 M3 设计基线：恢复 Thread 创建新 Session；旧活跃 Session 拒绝并发恢复；不完整 Turn 显式标记 Interrupted；悬空 Call 记录 OutcomeUnknown 并投影为失败 Output；持久日志保留全量事实，运行态 History 只重建有效投影。
- 完成 M3 设计基线的对抗性走查，补齐 ThreadCreated、TurnFailed 终态和“先持久化事实、后推进副作用”的写入顺序；Session 不作为可恢复对象持久化，SessionId 只标注事实来源和局部 ID 作用域。十个恢复验收场景已写入行为契约，没有剩余阻塞决定。
- 完成 M3.1 持久事实与正常恢复：JSONL 记录 Thread 范围顺序和来源作用域；Agent 在 Model、工具与成功返回前耐久提交对应事实；新 Session 从完整成功/失败 Turn 重建 History 并复验 Repository Binding。CLI 提供 `thread create/show` 和 `ask|trace --resume`。
- 实现 M3.2 崩溃恢复：无终态 Turn 幂等追加 `Interrupted`，悬空 Call 先追加 `CallOutcomeUnknown` 并投影为不可作为证据的错误 Output；真实 Output 保留，未提交 Assistant 不投影。未换行的末尾字节在独占写权下修剪，完整坏记录稳定失败；OS sidecar 锁阻止第二个 writer 且随句柄关闭自动释放。
- 学习者接受 M3.2：确定性 walkthrough 通过逐步交互展示崩溃尾部、只读检查、实际修复报告、新 Session ModelRequest History 与幂等恢复；`trace --resume` 在 Agent Trace 前投影 store 实际报告的恢复动作。
- 实现 M3.3 容量与显式 compaction：完整 ModelRequest 使用供应商无关规范 JSON UTF-8 字节计量；超限在 Model 前记录 Trace、持久化 `TurnFailed(context_limit)` 并稳定失败。`JsonlThreadStore::compact` 和 `thread compact --summary-file` 追加完整 checkpoint，旧日志保留，恢复投影使用最近摘要加后续事实；聚焦测试覆盖超限、空摘要、伪造边界、Provider 映射和 CLI 入口。确定性 walkthrough 已展示实际超限 Trace、持久事件、旧日志前缀和 checkpoint 后 ModelRequest History。
- 学习者完成 M3.3 交互与 Trace 走查并接受实现；M3 历史、恢复、容量和显式 checkpoint 主线完成，进入 M4 真实仓库压力测试。

## Accepted decisions

- 与 `D:\Program\codex` 保持工程和版本控制独立。
- 第一版为非交互 CLI，只提供 `list_files`、`search_text`、`read_file` 三个只读工具。
- 早期 M1 先用确定性 Model 测试替身和 fixture repository 固定行为；接入真实模型后，测试替身只留在测试树，不作为产品 Provider。
- 默认实现语言为 Rust，目标代码库保持语言无关。
- 第一阶段不使用高层 Agent 编排框架。
- 项目已经初始化独立 Git 仓库；Git 根目录是 `D:\Program\CodebaseAgent`。
- M1 按可运行、可解释、可测试的薄切片推进；只关闭当前切片的阻塞决定，不做全量前置设计。
- 学习者与 Agent 按 [WORKFLOW.md](WORKFLOW.md) 协作；实现前先做轻量对抗性审查，无阻塞问题时直接推进当前切片。
- 输入在 M1.1 仅为自然语言；图片、音频和文件输入不进入当前范围。
- Model 成功时返回回复内容；Agent 将其标记为完成而不改写文本。
- Model 失败时，Agent 返回稳定错误分类并保留诊断；Interface 负责用户提示，第一版不自动重试。
- M1.2 使用 ScriptedTool 隔离文件系统；工具结果可以成功或非致命失败，两者都形成 Output 并进入下一次模型请求。
- 内部 CallId 由 Agent 在记录 Call 前以当前运行内的确定性序列生成；History 校验唯一性和配对，工具不接触 CallId。
- CallId 只表达 Call/Output 关联，不能作为事件顺序；ProviderCallId 由 Model adapter 提供并保存在 Call 中，不被信任为内部或跨 Step 唯一身份。
- History 保存 Model 可见事实，Trace 保存操作者可见执行过程；最小 Trace 不复制参数、工具正文或诊断，也不回流给 Model。
- History 拒绝 Call 时不执行工具；拒绝 Output 时不继续请求 Model。两者作为 Harness 一致性错误终止 Turn，并由 Trace 记录拒绝位置。
- Repository Binding 创建时规范化一个必须存在的目录；工具路径必须相对且不含 `..`，符号链接解析后仍须位于根内。根内链接允许，根外链接拒绝，不存在目标返回 `NotFound`。
- M1 路径安全不覆盖对抗性并发替换路径组件的 TOCTOU；扩大到主动恶意仓库前需改用目录句柄或 capability 访问。
- 从 M1.3 开始提供 `ask` 和 `trace` 两个独立命令视图：用户视图不显示 Trace，操作者视图不回显问题、工具正文、最终回答或模型诊断；M1 中二者分别运行同一确定性场景。
- ThreadId/SessionId 由创建或恢复 Agent 生命周期的 composition root 或后续管理器提供，不是由用户、Model 或远程 Provider 生成；Agent 在 Session 内生成 TurnId 和 EventSequence，在每个 Turn 内生成 StepId。生命周期 ID 表达归属，EventSequence 表达事件顺序。
- Trace 的事件语义和生命周期归属是 Harness 主线；外部 TraceSink 只是可替换输出基础设施，在出现真实消费者前不为它建立 M1 抽象和失败策略。
- Provider 传输空闲由 Model adapter 的 HTTP 配置约束；单次模型请求的总等待预算由 Agent 执行。30 秒只表示达到等待观察阈值，不能声称 Provider 已无响应。
- M2.1 的 DeepSeek CLI 默认模型为 `deepseek-v4-flash`，允许显式 `--model` 覆盖；首版仍关闭 thinking 且不自动重试。
- 一次模型响应可以产生一个有序 FunctionCallBatch；History 原子记录完整批次后，Agent 才执行任何成员。普通工具失败不取消同批后续调用，下一次 Model 请求等待整个批次完成。
- AgentLimits 显式包含每 Turn 工具调用总预算和并行调用上限。当前 CLI 将前者暂定为 16、后者设为 1；实现拒绝大于 1 的并行配置，避免配置声称与实际能力不一致。
- Agent 拥有稳定的代码理解 instructions，并在每个 Step 组装 ModelRequest；instructions 不进入 History，Provider adapter 只负责协议映射。该指令要求代码事实基于仓库证据、未验证内容不冒充事实、关键结论尽可能引用相对路径和行号、证据不足时说明无法确认，但不固定回答深度或格式。
- 后续切片先分类为控制面、机械实现或混合切片：控制面由学习者先设计，机械实现由 Agent 直接完成并解释，混合切片先确认外部语义；简单批准 Agent 方案不替代控制面设计与完成后的理解复核。
- 敏感路径排除由 Repository Binding 统一拥有，并同时应用于调用方词法路径与规范化后的真实仓库相对路径；所有仓库工具成功响应都以最终 JSON 序列化大小不超过 32 KiB 为后置条件。
- M3 将持久 Thread 事实、Session 运行态 History 和每 Step ModelRequest 分为三层；恢复只重建事实与绑定描述，不恢复旧对象、文件句柄、网络请求或异步任务。
- `TurnCompleted` 是 Turn 的提交标记；恢复者对不完整尾部追加幂等的 Interrupted/OutcomeUnknown 事实，不自动重试结果未知的工具调用，也不把结果未知描述为工具执行失败。
- Thread 持久日志使用独立的全局记录顺序；Call 的持久身份包含 Session 作用域。恢复后的新 Session 使用当前 instructions、ToolSpec 和 Provider 配置，旧配置只可作为审计元数据而不进入 History。
- Thread 永久保留全量事实；M3.3 在模型上下文超限时稳定失败，并通过显式 compaction 写入完整 checkpoint，恢复时从最近有效 checkpoint 加后续事实生成模型投影，不自动生成摘要。

## M1 incremental slices

M1 的最终完成条件不变：离线、确定性地跑通 `search_text -> read_file -> answer`，并通过路径边界、Call/Output 因果关系和循环终止测试。实施拆为以下切片：

| 切片 | 只解决的问题 | 完成证据 | 状态 |
| --- | --- | --- | --- |
| M1.0 事件剧本 | 正常闭环中发生什么、证据边界是什么 | fixture 问题、标准答案和正常事件序列已确认 | `completed` |
| M1.1 无工具最小循环 | Agent 如何把用户输入交给 Model，并以最终文本成功结束或以模型错误失败 | 两条确定性测试通过；学习者已解释各层责任 | `completed` |
| M1.2 单次工具闭环 | FunctionCall、Tool Output、History、最小 Trace 和继续采样如何形成因果闭环 | ScriptedTool 正常/失败闭环、History 反例及 Trace 顺序测试已通过；学习者已完成走查 | `completed` |
| M1.3 完整 R1 | RepositoryBinding、三个只读工具和注册分发如何形成代码理解闭环 | fixture 上稳定通过 `search_text -> read_file -> answer` | `completed` |
| M1.4 可靠性门禁 | 路径逃逸、历史不一致、模型请求上限、完整生命周期标识和可审计 trace | 正常、对抗和失败测试全部通过 | `completed` |

后续切片可以影响前一切片的内部结构，但不得推翻已经确认的行为语义；需要重构时以测试保持行为稳定。

## Gate board

| 决定或交付物 | 状态 | 阻塞范围 | 解除条件 |
| --- | --- | --- | --- |
| M0 fixture 文件树、问题与标准答案 | `accepted` | 无 | 已确认入口追踪、同名干扰和证据不足场景 |
| 正常闭环完整事件序列 | `accepted` | 无 | 已确认每个 Step 的输入、Call、Output、证据范围与断言 |
| M1.1 输入与终止语义 | `accepted` | 无 | 已确认正常最终文本、结构化 ModelError 和不自动重试 |
| M1.1 最小 Rust 边界 | `accepted` | 无 | 已通过代码与测试走查，解释 Model、Agent 和 Interface 的责任 |
| M1.2 Call/Output 与 History 规则 | `accepted` | 无 | 已通过代码、测试和 Trace 走查；ProviderCallId 与内部 CallId 的边界已有反例测试 |
| M1.3 RepositoryBinding 路径安全 | `accepted` | 无 | 已固定根目录准入、相对路径、`..`、根内外符号链接、`NotFound` 和 M1 TOCTOU 威胁边界 |
| M1.3 RepositoryBinding 实现 | `accepted` | 无 | 聚焦测试通过，学习者确认继续工具实现 |
| M1.3 工具与输出上限 | `accepted` | 无 | 三个工具的参数、排序、截断、错误和敏感路径语义已确认 |
| M1.3 工具、R1 与命令实现 | `accepted` | 无 | 26 个测试与 Clippy 通过；学习者已运行并确认两条命令 |
| M1.4a 模型请求预算语义 | `accepted` | 无 | 明确限制每 Turn 的 Model::sample 次数，不将其误称为工具、耗时或循环限制 |
| M1.4a 模型请求预算实现 | `accepted` | 无 | 29 个测试与 Clippy 通过；学习者确认继续并要求单独提交 |
| M1.4b 生命周期 ID 语义 | `accepted` | 无 | Thread/Session 由上层提供；Turn/Step/Call 由 Agent 生成；事件顺序独立表达 |
| M1.4b 生命周期 ID 实现 | `accepted` | 无 | 生命周期聚焦测试与完整回归通过；学习者确认作用域语义 |
| M1.4c 外部 Trace 投递 | `deferred` | 无 | 它是基础设施而非 Harness 主线；出现文件、OpenTelemetry 等真实消费者时再决定接口和失败策略 |
| M2.0 首个 Provider 认证路径 | `accepted` | 无 | 学习者确认可创建并使用 DeepSeek API key；OpenAI 账号登录不作为 API 凭据 |
| M2.0 客户端与凭据边界 | `accepted` | 无 | 使用 `genai`；用户通过进程环境或被忽略的本地环境文件保存 key，应用不写入、不回显凭据 |
| M2.0 thinking 协议状态 | `accepted` | 无 | 首版显式关闭 thinking，不在通用 History 之外建立供应商续接状态 |
| M2.0 重试语义 | `accepted` | 无 | 首版不自动重试；每次 Agent 模型请求只触发一次 Provider 请求 |
| M2.1 请求超时 | `accepted` | 无 | 连接 15 秒、读取空闲 300 秒、等待观察 30 秒、Harness 总期限 300 秒；`DeadlineExceeded` 不等同于证明 Provider 死亡 |
| M2.1 Provider 映射实现 | `accepted` | 无 | ToolSpec、History、ProviderCallId、流式响应和错误分类的确定性测试及完整离线回归通过 |
| M2.1 多工具调用批次 | `accepted` | 无 | 批次原子写入、Provider 顺序串行执行、失败继续、预算整批拒绝和 DeepSeek 协议重建测试通过 |
| M2.1 真实 DeepSeek 闭环 | `accepted` | 无 | Rust fixture 上真实 `trace` 完成多工具 Model—Tools—Model 闭环，真实 `ask` 返回与仓库一致的入口和直接调用关系 |
| M2.2 最小依据回答与上下文组装 | `accepted` | 无 | 实现、确定性组装/映射测试和 C++ C1/C2 真实验证已完成；学习者能够解释 History、ModelRequest、Provider 映射和 Codex rollout 的边界 |
| M3 历史与恢复设计基线 | `accepted` | 无 | 十组控制面决定与派生写入顺序已进入稳定文档；正常、崩溃、损坏、仓库和容量共十个场景完成对抗性审查 |
| M3.1 持久事实与正常恢复 | `accepted` | 无 | 10 条聚焦恢复测试、CLI 生命周期测试、其余离线回归和 Clippy 通过；完整 Turn、新 Session、写入顺序、Session 作用域 Call 引用和 Repository Binding 已验证 |
| M3.2 崩溃尾部与独占写入 | `accepted` | 无 | walkthrough 与恢复 trace 展示实际修复和新 Session History；8 条故障测试覆盖真实 Output、未提交 Assistant、残缺末行、部分修复、inspect、恢复报告和独占写入 |
| M3.3 容量与显式 compaction | `accepted` | 无 | 规范字节容量、Provider 前失败、checkpoint 边界、旧日志保留、恢复投影和显式 CLI 的回归与 walkthrough 均通过；学习者已接受 |
| M4.1 熟悉的小型业务仓库 | `design` | M4.2 | 待固定仓库、问题、预期证据、Trace 观察点和失败判据 |

`blocked` 表示当前切片存在明确前置条件；`deferred` 表示尚未到需要作决定的切片，后续 Agent 不得提前展开。

## Deferred decisions

以下问题不影响 M1.1，不在当前切片讨论：

| 问题 | 推荐方向 | 进入何时决定 |
| --- | --- | --- |
| Thread/Session/Turn/Step 的具体表示和生成 | 只为可观察性与生命周期引入实际需要的强类型 ID | M1.4 |
| ToolRegistry 使用 enum 还是 Handler trait | 根据第二种工具出现后的真实差异决定 | M1.3 |
| 同一进程是否连续输入多个问题 | 第一版单次问答；领域语义不封死多 Turn | M1 CLI 设计 |
| `search_text` 使用库还是调用 `rg` | 第一版库实现，后续把 `rg` 作为适配器 | M1.3 工具设计 |
| 符号链接全部拒绝还是解析后复验 | 优先解析后复验，但必须先固定跨平台反例 | M1.3 repository 设计 |
| OpenAI API 接入 | 当前只有账号登录，不能作为独立 Harness 的 API 凭据；以后具备独立 API key 和计费时再进入 | M2 后续 Provider |
| 外部 TraceSink、OpenTelemetry 和投递失败策略 | 保留内存 TraceRecord 为 Harness 事实；出现第二个真实输出目标时再增加薄适配器 | M3 或产品化观测需求出现时 |
| Provider 实时活性与恢复策略 | 当前依赖底层 read timeout、Harness 总期限和 Turn 结束后可读的内存 Trace；后续补充响应头/keepalive/首个语义事件的分阶段观测、实时 Trace 投递、用户取消、基于实测分位数调参，以及仅针对暂时性错误的有界退避重试 | 若未来启动取消专题，或真实 Provider 验证证明当前信息不足时提前 |
| 工具调用总预算初值 | CLI 当前显式使用 16，只是防止单次/多次模型响应扇出失控的 M2 验证值；C++ C2 的一次真实 Trace 已使用 13 次工具调用和 6 次模型请求，样本不足以校准长期默认值，但证明 16 对证据不足探索并不宽裕 | 获得一批真实 Provider 运行样本后，最迟在 M4 大仓库验证时 |
| 工具并行执行 | 已建立 `max_parallel_tool_calls` 配置和按上限分组的调度边界，当前只接受 1；大于 1 前需先增加取消传播、工具并发安全分类、异步/可重入执行边界、结果按模型顺序提交及竞态测试 | Future study 5，仅在学习目标主动开启时 |

本文件只保存仍会影响下一动作的过程事实。决定被接受后，应写回对应稳定文档；过期状态直接替换，不追加聊天式历史。
