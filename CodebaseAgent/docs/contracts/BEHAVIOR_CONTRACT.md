# Behavior Contract

这组文档规定 CodebaseAgent 已确认、需要由测试守住的可观察行为。主要供学习者、实现 Agent 和行为审查者按主题查阅；不是用户手册、当前任务状态或实现说明。实现类型与第三方库可以变化，但不能在没有明确决定和测试更新的情况下改变这些语义。

| 行为领域 | 唯一契约位置 |
| --- | --- |
| Turn 的核心实体、循环、不变量与跨领域终态 | 本文 |
| Subagent 创建、通信、容量和生命周期 | [协作契约](SUBAGENT_CONTRACT.md)（目标行为，实现进度见STATUS） |
| 取消和模型请求重试 | [Turn 控制契约](TURN_CONTROL_CONTRACT.md) |
| Thread 持久事实、恢复与自动压缩 | [持久恢复契约](PERSISTENCE_CONTRACT.md) |
| 宿主状态的分区同步、接纳与模型身份 | [World State契约](WORLD_STATE_CONTRACT.md) |
| 仓库工具与只读安全边界 | [仓库访问契约](REPOSITORY_CONTRACT.md) |
| 公开搜索、网页正文、会话内存续读与来源 | [网页检索契约](WEB_RETRIEVAL_CONTRACT.md) |
| 通用外部 MCP 的配置、工具准入与生命周期 | [MCP 客户端契约](MCP_CONTRACT.md) |
| 项目根规则的读取、作用域与轮次快照 | [项目规则契约](PROJECT_INSTRUCTIONS_CONTRACT.md) |
| 有效权限、受限命令及沙箱边界 | [权限执行契约](PERMISSION_EXECUTION_CONTRACT.md) |
| 显式文件编辑、部分结果与Turn累计差异 | [编辑契约](EDITING_CONTRACT.md) |
| Skills 默认来源、使用清单、压缩与按需重读 | [Skills 接入契约](SKILLS_CONTRACT.md)（已确认目标行为，实现状态见 STATUS） |
| 桌面端、共存与交互边界 | [桌面契约](DESKTOP_CONTRACT.md) |
| 输入输出与 CLI/TUI | [界面契约](INTERFACE_CONTRACT.md) |
| 输入框文件／目录路径引用与搜索生命周期 | [文件路径引用契约](FILE_REFERENCES_CONTRACT.md)（已确认目标行为，实现状态见 STATUS） |
| Trace 生产、作用域与进程内观察 | [观测契约](OBSERVABILITY_CONTRACT.md) |
| 模型服务配置、选择、认证与目录 | [模型接入契约](MODEL_SERVICE_CONTRACT.md) |
| 模型请求、完整响应与历史状态续接 | [模型协议契约](MODEL_PROTOCOL_CONTRACT.md) |
| 全体系本地诊断日志、过滤、保留与故障隔离 | [日志契约](LOGGING_CONTRACT.md) |

每条规则以所属主题文件为唯一权威；跨主题引用只给出链接，不复制规则。[能力索引](../capabilities/README.md)描述当前实现与回归证据，[STATUS](../STATUS.md)决定当前切片，[ARCHITECTURE](../architecture/ARCHITECTURE.md)说明模块责任。

## Core entities

- **Thread**：一次可持续、后续可恢复的编码会话身份。
- **Session**：Thread 在当前进程中的运行体，持有 Repository Binding、模型和工具服务。
- **Turn**：一个用户请求从开始到完成、失败或取消的执行边界。
- **Step**：Turn 内一次模型采样使用的稳定请求快照。
- **ModelRequest**：某个 Step 实际交给 Model 的上下文投影，由稳定 Agent instructions、当前完整 History 和当前 ToolSpec 组成；它不是另一份持久 History。
- **FunctionCallBatch**：一次模型响应中按 Provider 顺序产生的非空 FunctionCall 集合，在 History 中对应一条助手工具调用消息。
- **FunctionCall**：批次内一个结构化工具意图；同时保存 Agent 分配的内部 `call_id` 和模型适配器提供的 `provider_call_id`。
- **FunctionCallOutput**：工具执行、拒绝或失败后返回的结构化结果。
- **Repository Binding**：当前 Session 的规范化仓库身份与工具默认目录；不携带授权。

ThreadId 和 SessionId 由创建或恢复相应生命周期的上层提供，并且不得为空；这里的“上层”是创建 Agent 的 composition root 或后续生命周期管理器，不是用户、Model 或远程 Provider。Agent 校验并持有这两个身份，在 Session 内生成单调递增的 TurnId，在每个 Turn 内从 1 开始生成 StepId。CallId 继续由 Agent 在 Session 运行范围内生成。任何单独 ID 都不被解释为全局事件顺序。

## Default coding behavior

系统指令将 CBA 定位为编码 Agent，并表达以下任务行为；这些指引不替代下文运行时不变量或领域权限契约，不能仅凭指令存在就宣称真实模型已通过任务验收。

- 用户提出实现或修复请求时，推进代码定位、聚焦修改、适当验证和结果交付；已有信息足够时持续执行，仅在影响目标、范围或重要取舍的问题无法合理确定时澄清。
- 分析、讨论和代码问答按请求范围完成；用户明确要求先分析或暂不修改时，不产生超出该范围的修改。这不是独立只读或 Plan 模式，不额外引入模式切换状态。
- 修改前获取相关代码和项目约定的证据，保持改动聚焦并保留用户已有工作；不得把未经核实的实现、调用关系、配置或验证结果说成事实。
- 按项目要求与改动性质选择必要检查，不固定要求每次修改编译或运行全量测试。可处理的失败继续定位；受限时如实说明阻碍，不通过换工具或命令包装绕过权限拒绝。
- 交付说明分别陈述实际修改、验证结果和未完成事项；命令退出成功、Turn 完成及业务验收是不同事实，不相互替代。

稳定指令正文位于 [`src/prompts/coding.md`](../../src/prompts/coding.md)，由 Agent 编译时嵌入；工具能力与权限说明改由[World State](WORLD_STATE_CONTRACT.md)以宿主历史事实提供，[项目规则快照](PROJECT_INSTRUCTIONS_CONTRACT.md)在接纳的 World State 位置投影为独立 user 项，规则不是宿主授权。稳定正文修改需重新构建安装后生效，不新增该正文的运行时配置或加载机制。

## Normal turn loop

```text
接收用户请求并创建 Turn
  ↓
组装当前 Step 的 ModelRequest 快照
  ↓
组装 Agent instructions、历史和工具说明
  ↓
请求 Model
  ├─ 完整回答且无待处理调用 → 提交助手消息
  │    ├─ 可 Steer 入口有待输入 → 记录输入，继续下一 Step
  │    └─ 无后续采样 → 关闭准入、处理剩余输入并完成 Turn
  └─ 一个或多个 FunctionCall
       ↓
     为整个批次分配 CallId，并原子记录批次
       ↓
     按批次顺序调度 Registry 查找与工具校验
       ↓
     Handler 在该工具获准的资源范围内执行
       ↓
     记录对应 Output
       ↓
     开始下一 Step
```

## Required invariants

1. 初始用户问题启动一个 Turn；一个 Turn 可以有多个 Step，也可以在显式 Steer 入口接收多条补充输入。接收、记录及消费边界见 [Turn 控制契约](TURN_CONTROL_CONTRACT.md#running-input--practice-0006-m05)。
2. 每个 Step 使用稳定的 Agent instructions、模型设置、工具视图和 Repository Binding；instructions 不写入 History，由 Model adapter 映射为供应商 system message。
3. 同一模型响应中的 FunctionCall 必须保持为一个有序批次；整个批次成功写入 History 后，才可执行其中任何工具。
4. FunctionCallOutput 必须通过 `call_id` 配回原调用。
5. 内部 `call_id` 由 Agent 在接受工具意图后、记录 Call 前生成；History 只校验和保存该身份，工具不生成或改写它。
6. `provider_call_id` 由 Model adapter 提供并保存在 Call 中，只用于无损重建供应商协议关联；它不替代内部 `call_id`，也不被假定为跨 Step 或 Session 唯一。
7. 未知工具、参数错误、文件不存在和读取拒绝不会触发未定义外部动作。
8. 非致命工具失败作为 Output 进入下一 Step，使模型有机会修正。
9. 仓库工具的文件访问只能落在当次规范化目录内，缺省为 RepositoryRoot；显式目标遵守相同有效权限，不改 Session 绑定。Skills 的读取只允许进入按 [Skills 接入契约](SKILLS_CONTRACT.md)发现的本地包，不改变仓库工具边界，也不授予任意文件访问或执行能力。
10. 所有工具结果必须受文件大小、行数、匹配数和输出长度硬上限约束。
11. 最终代码事实应来自本 Turn 获得的仓库证据；不得把未验证的实现、调用关系或配置说成事实。关键结论尽可能引用相对文件路径和行号，证据不足时明确说明无法确认，但不强制固定回答层级或逐句引用格式。
12. 模型只返回完整回答且没有待处理调用时，可 Steer Turn 还须复查待输入，再完成收尾；普通单问题入口保持原结束行为。Turn 结束后 Thread 仍然存在。
13. Session 关闭不会删除已经记录的 Thread 事实，也不会假装旧文件句柄和异步任务可以恢复。
14. Turn 不设置模型请求次数或工具调用总次数门禁。模型提出合法工具批次时继续执行和回传，完整回答按上述待输入及收尾边界结束；StepId 和 CallId 只表达执行事实，不承担次数预算。每次模型请求前仍检查当前上下文容量。
15. 普通工具默认没有通用固定并发数字，按下节使用能力声明调度；显式并行上限为 `1` 时保持已有串行执行及逐项提交行为。实现证据见[运行时能力](../capabilities/agent-runtime.md)，当前工作见 STATUS。

## Tool scheduling by Step capability — practice 0005

- 模型或上层工作流表达业务依赖：需要 A 结果的 B 应在后续 Step 产生。Harness 不分析工具名称、路径或参数来猜测依赖，也不构造通用 DAG。
- 工具注册项声明 Shared/Exclusive，工具保证自身的并发安全。Shared 可以和其他 Shared 重叠；如显式设置批次上限则遵守。Exclusive 等同一批次在途调用排空后独占。采用批次输入顺序公平性：Exclusive 到达待调度队首后，后续 Shared 不得越过它。
- 整批 Call 持久化后才能启动任一工具。Shared 完成后可以按输入顺序补位；每次新启动前必须检查取消。已观察到取消则不补位，已经补位的调用按运行中调用处理。
- 完成事件反映 Agent 接受真实结果的先后，不等待历史位置；并行批次在内存按 Call 位置收集结果，整批取得最终结果后按原 Call 顺序提交 Output。上限为 1 保留逐项提交兼容路径。每个结果始终由原 call_id 唯一配对。
- 普通工具失败形成自己的失败 Output，不取消兄弟调用。下一次模型请求必须等所有 Call 收口、所有 Output 提交成功及批次调度许可释放；取消后不进入下一 Step。
- 调度或历史一致性致命错误停止批次继续推进，不伪装为普通工具失败；持久化失败遵循现有 Session fail-stop。已提交事实不回滚。
- Step 调度与资源监管是不同边界。默认不为所有普通工具再设数字池；同一 Thread 未确认退出的普通 Worker 仍参与该 Thread 的互斥，不能通过取消等待绕过。显式共享执行容量继续保护实际普通 Worker（不包含已移交的续接命令与 Coordination），真实资源的额度由各自所有者管理。明确容量耗尽或 Worker 启动失败返对应错误，不无限等候；取消后可开始新 Turn，但不伪造旧资源已释放。

- 托管应用切换会话或替换 Agent 时必须保留同一监督域；同 Thread 的遗留工作限于其普通准入作用域（显式共享容量则沿用共享域的保护）。父子默认共用清理事实，不共用普通准入小池。取消请求、结束等待和实际退出是不同事实。执行层持续持有工作并确认退出后回收资源；同步阻塞操作没有立即终止保证。执行层的清理诊断不成为新的模型工具结果，也不改变已提交 Output。

- 宿主权限内的受限进程由资源拥有型 Worker 执行。只有具有真实启动事实的可续接命令可归还普通调用准入；仍由命令所有者和原 Worker 监管，实际进程不因早期 Output 而退出。同步命令、启动未确认或归还准入前清理未确认仍保留普通占位；若启动错误或 Worker panic 无法取得确认，保守保留相应所有者的占位。应用关闭先拒绝新准入并请求清理，不伪造持久 Turn 取消。模型 `run_command` 的准入及写入范围由[权限执行契约](PERMISSION_EXECUTION_CONTRACT.md)规定，内部适配器本身不生成授权。

取消结果分类见 [Turn 控制契约](TURN_CONTROL_CONTRACT.md#parallel-batch-cancellation--practice-0005)；内存结果与持久事实的边界见 [持久恢复契约](PERSISTENCE_CONTRACT.md#parallel-result-durability--practice-0005)。

## Completion and failure

### Successful completion

模型提供完整回答，没有尚未处理的 FunctionCall，并已按输入控制契约完成待输入复查和准入关闭。单条助手消息完成与整个 Turn 完成分开。

### Recoverable tool failure

工具不存在、参数错误、路径不存在、输出过大或访问被拒绝。这些结果记录为 Output，模型可以修正或说明限制。

### Turn failure

历史不一致、Output 找不到对应 Call、模型协议无法解析、上下文容量超限或不可恢复内部错误会结束 Turn 并保留可诊断状态。用户取消按实践 0004 的独立终态处理，不归类为普通失败。

Agent 不以固定模型请求数或工具调用数预设任务长度。正常结束依据模型返回最终回答且无待处理调用；启用 Steer 时还须处理已准入输入与收尾竞争，不能仅凭一条回答结束 Turn。容量或模型失败不伪装成任务完成。上下文容量及 checkpoint 的具体规则见[持久恢复契约](PERSISTENCE_CONTRACT.md#context-capacity-and-continuation)，取消、输入与尝试的具体规则见[Turn 控制契约](TURN_CONTROL_CONTRACT.md)。

History 拒绝记录 Call 时，不得执行对应工具；History 拒绝记录已执行工具的 Output 时，不得继续请求 Model。两者都是 Harness 一致性失败，不得伪装成可恢复工具失败。


## Acceptance scenarios

确定性 fixture 的文件树、问题、标准答案和正常事件剧本见 [fixture repositories](../../tests/fixtures/repositories/README.md)。该文件提供测试输入，不取代本节的稳定验收语义。

1. 搜索候选、读取精确范围，并让关键结论尽可能带相对路径和行号。
2. 模型请求不存在路径，收到错误后修正。
3. 模型请求未知工具，Registry 拒绝且没有外部读取。
4. `../secret.txt`、作为相对文件参数提交的绝对路径、以及逃出调用根的链接均被阻止；显式 `cwd` 单独受宿主权限和根复验。
5. 搜索命中过多和文件过大时返回有界结果与截断信息。
6. Output 与 Call 使用相同的内部 `call_id`，ProviderCallId 作为独立协议身份保存在 Call 中，且顺序可审计。
7. fixture 缺少答案时，最终输出明确表示证据不足。
8. 相同 Harness 能处理 Rust 和 C++ 两种 fixture repository。
9. 模型显式失败时，Turn 返回稳定错误分类、保留诊断原因且不产生伪造回答。
10. 界面回答与诊断事件保持边界：Trace 不包含用户问题、工具正文和最终回答；早期 ask/trace 输出入口已退役，Agent 与 TUI 的隔离仍由确定性测试验证。
