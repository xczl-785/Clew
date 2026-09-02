# Current Status

## Process contract

| 字段 | 当前值 |
| --- | --- |
| Role | 当前教学、设计与实现工作的唯一过程状态入口 |
| State | `m1-completed` |
| Truth sources | 协作闭环来自 `WORKFLOW.md`；稳定行为来自 `BEHAVIOR_CONTRACT.md`；模块责任来自 `ARCHITECTURE.md`；里程碑目标与顺序来自 `PRACTICE_PLAN.md` |
| Downstream target | M2 真实模型接入前的 Provider、凭据、网络失败、超时和重试语义设计 |
| Current exit condition | M1 已完成；没有仍阻塞 M1 的决定 |
| Post-exit disposition | 保持当前确定性基线，下一工作单元从 M2 的真实 Model adapter 契约开始 |

## Phase

`completed / M1 deterministic harness`

M1 已离线、确定性地跑通 `search_text -> read_file -> answer`。路径边界、Call/Output 因果关系、工具失败继续、模型请求预算、Thread/Session/Turn/Step 生命周期身份和独立事件顺序均有自动化证据；`ask` 与 `trace` 视图保持隔离。

## Current action

当前唯一推荐动作是：

> 在进入 M2 实现前，先确定首个真实 Provider 的认证方式，并设计网络错误、超时和重试语义；在该决定完成前保持 Model 契约和确定性测试基线不变。

步数预算是确定终止的最后保险，不是循环检测器。M1 不提供具有产品含义的通用默认值；每个 composition root 或测试必须根据场景显式配置。Token、工具数、墙钟时间、取消和主动循环检测属于独立预算或后续机制。

TraceEvent、TraceRecord、生命周期作用域和事件顺序属于 Harness 主线语义；内存记录与 CLI JSONL 是 M1 的验证载体。外部 TraceSink、文件/异步投递、OpenTelemetry 和投递失败策略属于可替换基础设施，当前没有第二个真实消费者，不作为 M1 门禁。

## Completed

- 确定项目是独立的通用代码库理解 Agent，而不是 Codex 专用工具。
- 建立六个模块的责任目录，以及集成测试和 fixture 目录。
- 建立 Mission、Behavior Contract、Architecture、Practice Plan 和 Codex Relationship 的文档边界。
- 将 Agent 启动入口收敛为 `AGENTS.md` 和本文件；设计、实现或接替工作再读取 `WORKFLOW.md`，其余文档按任务读取。
- 建立 Rust/C++ 两个确定性 fixture 的文件树、问题、预期证据和正常事件剧本候选。
- 确认 M0 的四个 fixture 场景与首个正常闭环；明确三步闭环不声称已读取 `Cargo.toml`。
- 重新审查 M1：确认其适合作为完整纵向里程碑，但不适合作为一次完成的首个学习与设计单元。
- 建立无第三方依赖的 Rust package，以及 Model、ScriptedModel、Agent 和结构化模型失败的最小实现。
- 用两条确定性测试证明成功回答原样返回，以及模型失败被分类并保留诊断；完整 `cargo test` 与格式检查通过。
- 学习者完成 M1.1 走查：确认 Agent 是控制主体、Model 可替换、错误按层流转，并理解本地化文本属于 Interface。
- 实现 ScriptedTool、InMemoryHistory、ToolCallIntent、FunctionCall、FunctionCallOutput 和单次工具循环；完整测试与格式检查通过。
- 实现由 Agent 产生的最小确定性 TraceEvent 和可运行示例；覆盖正常闭环、工具失败继续、模型失败和 History 拒绝。
- 学习者完成 M1.2 走查并运行示例，确认 Call/Output、失败继续和 Trace 语义。
- 增加独立 ProviderCallId：ScriptedModel 提供供应商身份，Agent 生成并绑定内部 CallId，History 保存映射；重复 ProviderCallId 不会复用内部 CallId。
- 实现 RepositoryBinding、RepositoryPath 和稳定 RepositoryError；聚焦测试覆盖有效/无效根目录、正常路径、绝对路径、`..`、不存在目标及根内外真实符号链接。
- 实现有界 `read_file`、`search_text`、`list_files` 和 ToolRegistry；固定敏感路径、二进制、大文件、数量与 32 KiB 输出边界。
- 在真实 Rust fixture 上跑通 `search_text -> read_file -> answer`，并增加输出互斥的 `ask` 与 JSONL `trace` 命令。
- 实现 ThreadId、SessionId、TurnId、StepId、EventSequence 和 TraceRecord；正常与失败路径证明 ID 表达归属、事件序号表达顺序。
- 完成 M1 可靠性门禁；将外部 Trace 投递明确归为后续基础设施，而不是当前 Harness 语义。

## Accepted decisions

- 与 `D:\Program\codex` 保持工程和版本控制独立。
- 第一版为非交互 CLI，只提供 `list_files`、`search_text`、`read_file` 三个只读工具。
- 第一版先使用 ScriptedModel 和 fixture repository，不接真实模型。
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
- ThreadId/SessionId 由 composition root 提供；Agent 在 Session 内生成 TurnId 和 EventSequence，在每个 Turn 内生成 StepId。生命周期 ID 表达归属，EventSequence 表达事件顺序。
- Trace 的事件语义和生命周期归属是 Harness 主线；外部 TraceSink 只是可替换输出基础设施，在出现真实消费者前不为它建立 M1 抽象和失败策略。

## M1 incremental slices

M1 的最终完成条件不变：离线、确定性地跑通 `search_text -> read_file -> answer`，并通过路径边界、Call/Output 因果关系和循环终止测试。实施拆为以下切片：

| 切片 | 只解决的问题 | 完成证据 | 状态 |
| --- | --- | --- | --- |
| M1.0 事件剧本 | 正常闭环中发生什么、证据边界是什么 | fixture 问题、标准答案和正常事件序列已确认 | `completed` |
| M1.1 无工具最小循环 | Agent 如何把用户输入交给 ScriptedModel，并以最终文本成功结束或以模型错误失败 | 两条确定性测试通过；学习者已解释各层责任 | `completed` |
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

`blocked` 表示当前切片存在明确前置条件；`deferred` 表示尚未到需要作决定的切片，后续 Agent 不得提前展开。

## Deferred decisions

以下问题不影响 M1.1，不在当前切片讨论：

| 问题 | 推荐方向 | 进入何时决定 |
| --- | --- | --- |
| Thread/Session/Turn/Step 的具体表示和生成 | 只为可观察性与生命周期引入实际需要的强类型 ID | M1.4 |
| CallId 的持久化范围 | 当前为 Agent 内确定性序列；ProviderCallId 映射已存在，持久化范围到 M3 决定 | M3 |
| ToolRegistry 使用 enum 还是 Handler trait | 根据第二种工具出现后的真实差异决定 | M1.3 |
| 同一进程是否连续输入多个问题 | 第一版单次问答；领域语义不封死多 Turn | M1 CLI 设计 |
| 历史是否立即写入 JSONL | 第一版内存，M3 再持久化 | M1.2 History 设计 |
| `search_text` 使用库还是调用 `rg` | 第一版库实现，后续把 `rg` 作为适配器 | M1.3 工具设计 |
| 符号链接全部拒绝还是解析后复验 | 优先解析后复验，但必须先固定跨平台反例 | M1.3 repository 设计 |
| DeepSeek、OpenAI 登录或 API 接入 | M1 全程离线；真实 Provider 属于后续里程碑 | M2 |
| 外部 TraceSink、OpenTelemetry 和投递失败策略 | 保留内存 TraceRecord 为 Harness 事实；出现第二个真实输出目标时再增加薄适配器 | M3 或产品化观测需求出现时 |

本文件只保存仍会影响下一动作的过程事实。决定被接受后，应写回对应稳定文档；过期状态直接替换，不追加聊天式历史。
