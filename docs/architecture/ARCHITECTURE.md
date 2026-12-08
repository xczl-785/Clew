# Architecture

[Desktop 窗口与 Rust 宿主分工](desktop.md)

## Architectural goal

结构首先保护三类行为：

1. 仓库读取受单次调用目录和宿主权限约束（默认 Repository Binding）；受限命令受宿主有效权限和原生沙箱限制；
2. 模型—工具循环的状态、因果关系和结束条件可测试；
3. CLI、模型供应商、存储和仓库增强能力可以替换，而不重写核心语义。

当前workspace包含主package `codebase-agent`、`crates/responses-protocol`、`crates/restricted-execution-mxc`、`crates/restricted-execution-seatbelt`及`crates/coding-patch`，分别承接协议校验、Windows MXC与macOS Seatbelt执行后端和固定版本补丁/差异算法。其余目录表示主package内责任边界，不为形式统一继续拆crate。MXC源码与锁文件归CBA统一维护，不再依赖兄弟工程。应用与helper分两次Cargo调用构建，只有后者启用`helper-backend`，避免feature统一把SDK引入应用依赖图。

详细设计按变化领域查阅：[模型接入](model-access.md)、[模型协议](model-protocols.md)、[交互展示](interaction.md)。总览保留系统责任与事实所有者。

## Module ownership

### `src/world_state.rs`

拥有environment、permissions、capabilities、skill_catalog分区的快照、纯差异生成、确定性渲染与校验，不读取来源、不持久化、不拥有History或权限。当前数据直接使用明确分区和字符串，不建立动态注册器、事件总线或第二个ContextManager。

`ToolExecutor::world_state`从现有有效权限及permission_context采集：环境仅bound workspace/platform，权限包含摘要及完整路径规则，能力保留原网页、编辑和命令说明。`Agent::current_world_state`额外组合SkillsSession目录视图，目录不再使用临时UserMessage前缀。权限实际生效仍由SessionFactory和执行层决定，World State不授权、不热加载权限配置；规则instruction_context继续独立投影。

Agent私有准备阶段将候选追加到完整请求并检查容量、取消，持久接纳后才安装History；保留History最后快照即比较基线，不维护另一份模型已读状态。model编码宿主身份及实际正文计量，thread_store保存同次更新的完整snapshot/changed，并以一个checkpoint恢复摘要、Skills、待采样输入与宿主状态。compactor可读准备阶段旧候选，最终Skills使用清单刷新/核对后单次捕获current_world_state用于replacement容量、checkpoint和安装；三者间不重复观察。子方背景过滤父状态，子方从自身来源建立状态。行为和验证入口见[World State契约](../contracts/WORLD_STATE_CONTRACT.md)与[能力说明](../capabilities/world-state.md)。

### `src/skills/`

Skills 本地基础层拥有来源根推导、有界发现、包身份与元信息/策略解析、同名消歧及包内文本读取。`roots` 从用户目录、绑定仓库祖先范围和 LocalDataRoot/skills 推导默认来源，额外根由调用方显式传入；不创建安装目录。`catalog` 保留元信息、来源和有界诊断，不持有全部正文；不完整扫描不能证明名称唯一。`package` 使用 serde_yaml_ng 解析 YAML，采用实际规范化路径和有界文件读取，包内链接不能扩大访问范围。

重读沿原发现入口复验身份和策略，返回当前正文，不提供旧版本恢复。`session` 持有当前目录快照、结构化选择及 Turn 范围权限；`tool` 适配真实读取工具，不另建执行循环。`facts` 定义已接纳 `SkillContext`、成功读取 `SkillUse` 和有界 `SkillUsageManifest`。使用清单从 History 中的显式正文、成功 Output 回执及 checkpoint 清单导出，不能以工具缓存或摘要文字替代事实来源。权限作用域见[Skills 契约](../contracts/SKILLS_CONTRACT.md#按需读取最新版)。

`SkillsSession`分别拥有最新观察、最后完整目录、发现revision、已接纳目录revision和Turn授权generation。发现结果带Session/revision标记，旧结果不能覆盖新状态；同Session刷新以独立扫描许可合并，许可随实际worker及结果保留至退出/接纳。来源不完整保留last-good并标未核实，当前禁用仍即时过滤；模型目录的身份优先预算、omitted和来源可信度由session渲染，不混进world_state纯比较模块。普通请求不再重投影旧使用清单的可用性，也不因目录元信息变化重注入正文。

`skills/watch.rs`复用notify原生后端，以约200ms窗口合并失效信号；只标记revision，不安装目录或写History。它拥有观察线程、弱回调及关闭回收，按既定来源根/包入口观察父层、缺失目标与链接替换，不拥有来源配置。纯库按需显式启动，应用SkillEnvironment/SessionFactory为普通、恢复及子方装配；监控失败只诊断，手动刷新和每Turn核对补偿仍可用。Agent在新Turn、失效Step、Steer及压缩安全边界安排刷新；Exclusive和共享容量不足均延期，不为补扫绕过执行域。

`agent/skills.rs` 是 Agent 私有准备阶段；宿主发现和显式加载复用 `ToolExecutionRuntime` 监督，不伪造模型 Call。正文组先经完整请求容量检查，再持久化 `SkillContexts`，之后才更新 History 和选择权限。自主读取继续沿原 Call/Output 提交链。`model/history_projection` 将显式正文和使用线索映射为带标签的方法文本，保持原生 Provider 事实与调用身份。

压缩候选同时携带摘要、使用清单和待采样协作输入，由 Agent 检查总容量；存在宿主状态时由`WorldStateCompactionCheckpoint`一并保存，否则沿用`SkillsCompactionCheckpoint`等已有格式，一次持久提交成功后再替换运行态投影。清单记录最近身份、当前可核实状态、裁剪标志和祖先来源，不保存正文恢复指针。`SubagentOrigin` 只提取当前可见 Skill 正文或已压缩线索，作为带来源背景；继承不生成子方工具读取事实。持久格式兼容约束见[Skills 契约](../contracts/SKILLS_CONTRACT.md#提交恢复与子方)。

SkillCatalog 不拥有 History、Turn 生命周期或工具调度；取消检查只拒绝接纳迟到读取，不声称可以中断宿主阻塞文件 I/O。应用入口与完整交付验证进度见 STATUS。

TUI 的 `InputEditor` 持有文字、光标、选择区及按字节范围绑定的 Skill 引用；候选框只持查询和当前候选，不拥有下一次输入的独立选择。提交先保存编辑器快照，再向 `TurnInput` 投影结构化身份；快照只服务提交失败及待发输入恢复，不是 History 或持久事实。`skill_popup` 拥有 token 识别、过滤及紧凑渲染，`skills_interaction` 协调入口与管理。领域层不依赖 TUI，已绑定名称不再次按名称解析。

`skills_interaction::SkillsRefreshUi`持有当前UI绑定的runtime和单个可取消Future，空闲tick只轮询revision/任务，不每tick扫描。活动Turn交Agent安排，切换/重绑定/提交取消旧UI等待，runtime继续拥有实际worker；不持有Agent或History。排队、后台执行、实际接纳完成及未就绪/未核实反馈由三语消息资源表达，失败同revision不自动反复提交。管理和popup使用last-good展示，读取权限仍由领域校验。

`SkillPackage` 持有可选 display_name/short_description，沿既有 openai.yaml 有界读取与刷新取得；访问器提供基础字段回退。TUI 候选单独持有展示字段并支持按显示名或真实名搜索；`SkillSelection`、模型目录和历史事实继续使用基础名称/描述，展示更新不构成身份变更。宿主只读取配置，不拥有作者文件的生成或同步生命周期。

三类路径中仓库读取工具只读其有效调用目录；Skill 包读取单独校验包边界，不伪装成第二个代码仓库。当前安全假设沿用普通本地文件系统非对抗性并发变化；规范化与打开之间的恶意 TOCTOU 替换防护并未因此得到增强。

### Subagent 运行时与应用适配

M3运行时分别持有驱动关闭令牌和每Turn取消令牌。中断在状态短锁内捕获活动令牌与原状态；新Turn换用新令牌，旧取消不会传播。关闭立即封准入，运行时保留共享join等待，应用在组锁外等待；工具等待被丢弃不丢失收口所有权。驱动结束后释放驻留名额，遗留同步工作继续由ToolExecutionRuntime计数。父方工具在M2五个工具基础上增加interrupt_agent与close_agent。

`src/subagents.rs::SubagentRuntime` 拥有直接子方登记、容量预留、取消令牌及 JoinHandle；每个常驻子驱动独占 Agent 并决定下一Turn，生命周期跨父 Turn。创建等待初始输入提交专用回执，不借助可丢弃观察事件，不等待子业务结束；清理完成后才释放名额。子方复用公共 Agent 循环及共享 ToolExecutionRuntime。

`src/collaboration_input.rs`拥有进程内有界邮箱、消息来源、去重及活动代数；公共Agent在安全边界提交协作事实，只在实际模型请求开始时反馈覆盖的输入。收尾接续由子驱动处理，不靠可丢弃观察通路，也不把消息准入/持久记录视为已采样。普通消息不能迫使最终答复后再次生成；未采样触发输入需要接续。终结通知携带来源Thread/Session/Turn和触发ID，尽力投递；不可执行时先关闭准入再清理未履行输入。

子驱动读取 Agent 当前调用的 `TurnExecutionReceipt`，不解析 Trace。回执只在 Agent 接纳启动后带该轮 ID，有存储时先耐久提交 `TurnStarted`；启动前结束没有轮次。初始输入保留普通模型请求已通过准入的收口边界，后续邮箱触发的请求覆盖仍由第一次采样尝试真正开始时确认，不能互相替代。回执在 panic 展开后仍可读，不写第二份终态或持久记录。

`src/subagent_context.rs::SubagentOrigin` 定义过滤后的祖先背景快照；Thread store 拥有其持久表示与恢复投影。`ToolCallContext` 在工具实际准入时借用父方当前已提交 History，适配器只复制所需背景，不获得 History 写权。

应用层`CollaborationOwner`由受管入口跨Turn/模型重建持有，按实际父Thread管理`SubagentSession`。后者组合SessionFactory、目录、父邮箱与子运行时；`SubagentTools`提供七个父协作工具，`ChildTools`只持父/自身邮箱及精确身份，不持整个组的Arc，避免循环所有权和递归工具类型。SessionFactory冻结启动容量，按ModelSnapshot独立装配子模型、压缩器及按宿主权限启用的读取、编辑与命令工具，复验仓库绑定和受控子文件路径。显式模型覆盖复用同一配置与账号目录。关闭先永久禁止准入，再停止和回收子方；同父模型重建复用组，实际切父或退出才shutdown，候选失败保留原组。验证范围见[Subagent能力](../capabilities/subagents.md)。

M4的`SubagentCatalog`绑定`ConversationCatalog`，拥有父子关系发现、保存的模型身份和永久关闭sidecar；只读inspect与有副作用的恢复open分开。Thread store仍独占对话事实与崩溃修复，元数据不争写JSONL。`SessionFactory::reopen_subagent`在Thread锁前后验证父关系、仓库、身份及关闭状态，以旧Thread、新Session装配历史；凭据从当前配置取得。`SubagentRuntime::restore_with_inbox`先准入容量再装配空闲驱动，不伪造初始输入。工具恢复适配器负责显式followup及新来源消息；普通消息不隐式恢复。永久close先保存标记再停止驱动，未加载close先取Thread锁；会话shutdown只卸载，不永久关闭身份。

`subagent_tools/view.rs::CollaborationView`是绑定父方`SubagentSession`的只读facade，由`CollaborationOwner::view`交给界面；它与`list_agents`复用类型化驻留/历史合并，不解析工具JSON。Catalog拥有`list_for_view`/`lookup_for_view`的目录、首条身份及生命周期检查；facade在组锁外通过`spawn_blocking`读取，驻留子方使用运行时保留的`ThreadReadHandle`，离线子方使用显示快照，返回前复验写方来源及父/子/仓库身份。只缓存有来源的初始任务及读取诊断，不持有另一份可执行History；运行状态独立取自子驱动，诊断不覆盖实时状态。此通路不能创建、恢复、派工或消费邮箱，前景导航归[交互架构](interaction.md#read-only-collaboration-routes)。

### `src/logging/`

`tracing` 的 span/event 是运行日志入口；专用 subscriber Layer 投影允许字段并通过有界队列交给后台 Store。Store 只拥有日志文件轮转、跨进程锁、容量预算与清理，日志 guard 由 main 持有至退出。日志不依赖配置文件成功加载，不拥有领域状态，也不把 UI 观察正文序列化。初始化安全校验使用该命令的只读仓库根；无法识别根时停用日志，业务路径继续。具体规则见[日志契约](../contracts/LOGGING_CONTRACT.md)。

### `src/agent/`

拥有：

- Thread、Session、Turn 和 Step 的生命周期；
- Session task 的统一运行与普通对话的模型—工具循环；
- 每个 Step 的 ModelRequest 快照组装；
- 拥有稳定的编码 instructions：正文位于 `src/prompts/coding.md`，与压缩提示词一样通过 `include_str!` 编译时嵌入；`model_instructions`仅返回固定正文。原能力与权限说明由World State宿主事实承接。规则快照经独立`ModelRequest.instruction_context`携带，由模型适配器投影为user消息，不混入基础system指令。普通请求、Skills准备、压缩及恢复容量检查使用同一完整请求来源，不新增提示管理服务或独立模式状态；
- 继续、完成、失败和取消的判断；
- 实践 0004 的取消与尝试策略：界面只发出请求，Agent 决定模型、压缩、工具调用和持久事实的停止与提交边界；将调用中止、底层执行结果未确认、未启动跳过与崩溃恢复区分开，不复用非控制型 RunObserver 作为取消入口；
- 每个 Step 的完整 ModelRequest 容量准入；Agent 使用供应商无关的 token window、输出预留和自动压缩阈值作控制面判断，并以最近一次 Provider 实测 input usage 加后续请求估算增量形成 hybrid 计量；`src/agent/context_limit.rs` 的规范字节门禁只保留为异常请求体安全兜底；composition root 显式配置两类上限；不设置模型请求数或工具调用总次数门禁；
- `compaction` 提供 Compactor 单次尝试契约与 `ModelCompactor`；后者以独立 Model 实例读取当前请求上下文、追加内置 Codex 压缩 prompt、移除工具并只接受最终文本，保留结构化模型错误但不自行重试。Agent 的 `sample_compactor` 用现有请求计时与重试配置管理候选返回前的尝试，独立于 Step 采样计时；replacement 校验、checkpoint 持久化和运行态 History 替换仍由 Agent 的私有上下文阶段负责，均不进入重试循环；
- `src/compaction.rs` 只定义 replacement history 生成契约；容量判断、有效缩减校验、失败终态与是否继续原 Turn 仍由 Agent 拥有，不引入第二套 History 或通用 ContextManager；
- 工具批次调度策略；`src/agent/tool_batch.rs` 是 Agent 的私有执行阶段，维护每个 Call 的 Waiting/Running/Finished/Recorded 状态，以 FuturesUnordered 等待独立工具结果；依工具声明和并发上限准入，按原 Call 顺序提交，不新增调度 service 或 History 所有者；
- 同一 Step 的模型采样总期限、等待观察阈值和有界重试；Agent 复用请求快照并决定是否再尝试，Model adapter 只报告故障类别及临时性；阈值事件不负责判断 Provider 传输是否存活；
- 接受工具意图后生成内部 CallId；
- 将 Model adapter 给出的 ProviderCallId 与新生成的内部 CallId 绑定；
- 调用模型、工具和历史能力的顺序。
- 生成最小结构化 TraceEvent；Trace 是执行投影，不是 Model 可见 History。
- 为自动压缩发布开始、成功或稳定失败原因；成功投影携带压缩前后 token/字节/History 计数和已持久化 checkpoint sequence，事件不包含摘要正文并且不参与压缩决策。
- 将 TraceEvent 包装为带完整生命周期作用域和独立事件序号的 TraceRecord。
- 在内存中保留当前 Turn 的 TraceRecord，供测试和 Interface 投影；外部观测库不拥有 Harness 的事件语义或生命周期 ID。
- 在记录 TraceRecord 后把同一记录交给可选的进程内运行观察者；观察投递不返回领域失败，也不控制 Turn。
- 向同一个运行观察者提供与 CallId、TurnId 和 StepId 关联的本地工具详情投影；该投影不改变低敏感 Trace 边界，也不是 History 或持久 Thread 的替代事实源。

`Agent` 是 Turn 生命周期的单一所有者。`agent/tasks.rs` 以私有 `SessionTask` 契约表达任务准备与执行，当前由 `RegularTask` 承接单问题、显式输入和协作唤醒；原 `run_turn`、带取消及 Steer 的入口和协作入口均委托到同一 `run_task` runner。runner 统一执行运行前准备、登记活动输入、提交 `TurnStarted`，并独占完成、失败和取消终态的持久化及 Trace；任务内部只返回结果或错误，持久化失败沿既有 Session fail-stop 边界处理。普通对话的 `run_turn_steps` 保留输入消费、Step 推进、响应提交与循环终止判断。

`agent/turn_context.rs` 只负责自动压缩阈值判断与请求容量门禁；`agent/context_compaction.rs` 的 `compact_context` 是共享的压缩机制，负责候选生成、Skills 与 World State 上下文、有效缩减及容量校验、取消边界、checkpoint 提交和 History 替换，成功返回已持久化的 `CompactionReceipt`。它发布压缩 Trace，但不提交 Turn 终态。`agent/model_sampling.rs` 处理单 Step 采样、尝试观察及响应归一。这些均为同一 Agent 的私有阶段，不新增状态所有者。Call batch 和工具 Output 提交同样保留为私有阶段；提交保持“候选 History 校验、持久化、运行态应用”的顺序。

`agent/turn_input.rs` 提供绑定单个 Agent 实例的 `TurnInputHandle`，短时互斥只保护活动 Turn 的输入准入、提交身份集合与待消费顺序，不跨模型/工具等待持锁。`ActiveTurnInput` 随执行作用域退出清理登记，句柄不能写 History 或自行启动执行。任务分类 `TaskKind` 与输入策略独立登记：Regular是否接受Steer由入口及协作inbox决定，Compact始终不可Steer，拒绝携带类型但不越过目标身份校验。显式 `run_turn_with_steering` 接受运行中输入；原 `run_turn`/`run_turn_with_cancellation` 在未配置协作 inbox 时保持单问题兼容行为。

`CompactTask`与`RegularTask`实现同一任务契约；公开`run_compaction`返回`CompactionOutcome`，复用共享压缩阶段并在checkpoint后结束，不进入普通Step循环。`TaskOutput`区分普通回答与压缩结果，单问题回答保留终态持久后安装的延迟投影。Thread起始事实、Trace和恢复视图透传TaskKind；旧缺省分类及未知类型的处理归持久契约。手动压缩不消费未记录邮箱输入，自动压缩继续是Regular内部阶段。TUI的本地动作及普通输入使用类型化有序队列，不新增执行或History所有者。

可 Steer 路径按消息提交完整助手回复，随后决定是否继续同一 Turn；消息持久化成功后发布 `UserMessageRecorded` / `AssistantMessageCommitted` 观察事件。`TurnFinishing` 表达采样结束进入收尾，不是关闭准入或模型已读证明；终态提交前关闭准入并处理剩余输入。观察投递仍不决定持久成功，回执事件含正文，不进入低敏感 Trace/日志。客户端待发队列与这些运行时输入是不同责任，已接入的 TUI 协调见[交互展示架构](interaction.md)。

不拥有具体文件读取、模型 HTTP 或 CLI 渲染。

### `src/repository/`

拥有：

- Repository Binding 的创建，以及“根目录存在且是目录”的准入检查；
- 根目录一次性规范化、工具相对路径解析、符号链接解析后的根内复验；
- 文件元信息、编码和大小限制；
- 工具可复用的底层只读操作。

RepositoryBinding 保存可持久化的仓库身份和缺省根；RepositoryAccess 组合绑定与当前会话的 EffectivePermissions，并为显式 cwd 创建单次目录视图；不会重新绑定或推导新权限。调用根内解析、读取、枚举和别名复验归 RepositoryAccess。权限规则及 read 判定归 `permissions`，访问层不得复制规则优先级；各工具不得自行实现根目录判断或独立名称黑名单。访问层在条目返回前过滤拒绝目标，工具负责查询、分页、文件格式和输出上限。

ToolRegistry 持有这一访问视图，无命令时也有明确权限快照；普通库构造使用只读默认快照，应用通过 SessionFactory 在各平台注入宿主权限。命令可用性不决定是否执行读取权限。可执行授权不从RepositoryBinding或History恢复；World State可以保存权限描述，receipt可以保存审批事实，两者都不能重建具体动作授权。资源基线恢复时重新计算，Thread模式读独立元数据，子方继承父上界；命令与仓库访问消费相应有效权限快照。

`RepositoryEditAccess`是每次编辑Call的受控文件视图，不改变四个读取工具的职责。它复用选中的调用根与有效权限，在实际文本读写、元信息查询及目录创建处检查路径和对象；`permissions::WritePermissions`拥有本Call的readonly存在性物化及写规则判定。补丁语法不进入repository，链接/硬链接及文本边界不分散到各个hunk处理器。当前访问仍有非对抗性TOCTOU假设，不因引入写接口宣称跨进程原子读改写。

### 项目规则来源与快照

`src/project_instructions.rs`拥有全局/项目来源发现、每目录候选选择、有效读取权限校验、预算与文本读取，以及带来源、作用域和截断状态的`InstructionSnapshot`。会话有效工作目录采用绑定工作区根，规则发现可按最近.git祖先标记向上扩展，但不改变RepositoryBinding或写权限。规则读取因此不借普通仓库工具扩大其根内访问契约，也不复制一套权限优先级。

应用在宿主Session配置阶段装配规则，ToolRegistry持有固定快照，通过独立的`ToolExecutor::project_instructions`访问器提供给Agent；`permission_context`只提供宿主能力与权限事实。SessionFactory覆盖普通新建、软件内恢复、按ID的resume、模型重建及子方装配；全局来源位于CBA自己的LocalDataRoot。子方继承父方已应用的全局文本，项目部分按子方环境重新加载。SubagentTools与ChildTools转发快照访问器，不共享活provider。

规则加载不创建工具Call或Worker；同Session后续请求只读内存，不为刷新阻断长命令poll/stop。ModelRequest独立携带规则，适配器负责user角色请求投影；History与Thread store仍只拥有真实提交事实，不记录规则消息或动态版本。规则快照不承诺与并发文件写入之间的原子一致性。稳定行为见[项目规则契约](../contracts/PROJECT_INSTRUCTIONS_CONTRACT.md)。

### `src/tools/`

`src/web/cache.rs`拥有每Session不可变网页正文、唯一引用、LRU与字符续读/find；`web/parallel.rs`只消费匿名Parallel MCP，使用官方rmcp和有界HTTP adapter，不拥有模型循环或History。`tools/web.rs`负责schema、该动作已批准network快照、取消接纳与32KiB结果投影。SessionFactory实际重建时创建独立缓存，父子不共享；授权视图只共享同Session资源，不重建缓存。完整正文不持久，普通工具摘录沿既有Call/Output提交。只读仓库工具不读取网页缓存路径。稳定行为见[网页契约](../contracts/WEB_RETRIEVAL_CONTRACT.md)。

长命令由同一ManagedWorker持有实际Execution；`restricted_execution/command_sessions.rs`拥有命令身份、每流有界保留区、独立的增量游标、停止请求和通知。只读回看同一份保留区，不等待或推动增量，不拥有底层进程。观察到真实启动后，可续接调用归还普通准入，命令仍持有实际进程占位；poll/stop分别通过Coordination返回新Output。最后宿主丢弃时请求停止，Worker不持有宿主guard；真实回收和Worker退出后才清实际监管记录。应用退出有界等待回收。未建立可续接所有权的同步/不确定工作仍占用普通执行保护；不新增授权或History。

Windows 的 `src/restricted_execution.rs` 是内置 `restricted-execution-mxc` crate 的薄消费适配，不另建审批或 History。`ManagedToolJob` 在现有执行域内持有进程 owner；一次结果通道和资源回收分开，supervisor 确认退出后才释放 permit，未确认异常保留 quarantine。普通 `ToolRegistry::new` 保持只读；应用组合根显式注入 `with_command_execution` 后注册 `run_command`。模块维护与详细接入说明见[内置 MXC crate](../../crates/restricted-execution-mxc/docs/codebase-agent-integration.md)。

`restricted_execution::ExecutionAdapter`按编译平台和明确选择的受限／无沙箱模式消费后端；Windows保留`MxcExecutionAdapter`兼容类型名，Mac消费独立`restricted-execution-seatbelt` crate。无沙箱启动复用Windows Job或Mac进程组的Execution owner，不是沙箱失败回退。Mac模块拥有固定来源策略算法／嵌入SBPL与posix_spawn，不依赖Codex或MXC运行时；CBA的Worker／续接／History继续拥有产品流程。`src/macos_shell.rs`仅准备固定`/bin/sh -c`和环境白名单。正常、恢复及子方由原装配入口注入，库默认构造不自动授予命令能力。

Mac回收确认只覆盖原进程组、直接child和输出reader，输出显式携带`reclamation_scope=process_group`；Windows仍为`job_tree`。不以重用统一bool抹掉平台差异，也不将Mac的原进程组机制宣称完整后代树监督。

`src/permissions.rs`拥有后端无关配置、路径解析、不可变有效权限和动作grant计算。`tools/approval.rs`解释完整工具申请、合并命令准入与资源审批、patch目标和单次联网；授权后克隆动作视图，复用原编辑差异和命令身份，不修改受限基线。显式补丁目标以实际目录进入批准对象和缓存键，启动时与原精确资源范围一起复验。`tools/run_command.rs`取得已授权cwd并组合shell准备与平台请求。`src/windows_powershell.rs`单独拥有绝对解释器、白名单环境、非交互argv、UTF-8与cwd兼容，不拥有审批。Windows卷发现和对象归一化仍归内置MXC。

`tools/command_policy.rs`是无状态纯命令分析器，按实际PowerShell／POSIX语法用内置tree-sitter grammar定位命令、复合和有限包装形式，产出普通或需处理的危险原因；未知语法不作为安全证明，分析不改写实际执行脚本。工具准备将其与资源需求合并为`AdmissionDecision`，原Action另携带宿主捕获的策略版本；broker锁内先核此版本，再处理Forbidden、Full和缓存。Forbidden产生未启动的`policy_deny`回执，不冒充人工／模型决定。分析器不持缓存、不调用reviewer或进程，既有最终`commit_start`仍负责实际启动线性化。

`src/approvals.rs`拥有宿主broker、父子共享策略版本、Session独立的有界缓存／失败证据、不可变动作和一次性Authorization。`agent/tool_batch`在真实Worker准入前等待决定；取得执行域许可后，Worker入口的`commit_start`与切档使用同一短锁，所有Allow／Full Access动作也经过门禁。旧决定不能错投到新Call，不以RunObserver或聊天文本回传授权。人工通过专用句柄响应；`approvals/model_reviewer`复用Model／Agent循环和四只读ToolRegistry，具有独立指令、上下文、期限与失败分类，不拥有真实动作执行权。政策选择、审查结果和启动事实分开，类型化receipt可随Output持久但不可重放。

`src/restricted_execution.rs`依据结构化后端事实生成diagnostic和启动error.message，不改变fact、rejection、退出码或回收事实，不按stderr猜沙箱拒绝。SessionFactory创建／恢复时读取宿主配置并生成受限基线，再装配模式／reviewer与审批Session；子方共享父broker但创建独立缓存。父模型重建保留同父协作组及其broker，更新reviewer；基线资源权限改变仍先关闭旧协作组。父TUI作用域退出、子Tools销毁关闭各自审批Session，旧token即失效。History不保存可重放授权；模型经World State获取实际模式和资源快照。详细行为见[权限契约](../contracts/PERMISSION_EXECUTION_CONTRACT.md)。

本地`ToolExecutionKind`区分Worker与Coordination：Worker沿原监督线程执行，在同 Thread（或显式共享域）保留普通准入与遗留工作约束；Coordination Future由Agent批次持有并直接轮询，不占仓库工作槽，不启动失管后台任务。两者继续服从批次并发、取消和唯一Output规则，取消drop协调等待不撤销已交给协作运行时的子方。具体工具名不进入通用执行循环。

拥有：

- ToolSpec、参数 Schema 和本地 Shared/Exclusive 能力声明；未声明默认 Exclusive。能力不是模型参数，不发送给 Provider 让模型决定准入；四个仓库只读工具声明 Shared；
- ToolRegistry；
- 参数解析和 Handler 分发；
- `list_files`、`find_files`、`search_text`、`read_file` 的行为适配；
- 把成功或失败转换成模型可见 Tool Output。

文件工具依赖 repository 能力，但不绕过它直接访问任意系统路径。实践 0004 的执行边界须能向 Agent 报告真实完成或调用中止；若中止后底层只读工作仍可能运行，执行层负责保持该工作的隔离、生命周期归属和显式执行保护，不得让晚到结果改写 Agent 已提交的 Output。新 Turn 不因遗留工作未退出而被拒绝；容量耗尽时新工具调用须及时报告稳定失败。具体中断手段按工具能力选择，不把一种底层机制伪装为所有工具的终止保证。

`tools/execution.rs::ToolExecutionRuntime` 拥有一个执行域。应用组合根创建它，托管 TUI 在会话循环之外持有它，每个新 Agent 注入同一实例的 clone，因此 /new 和切换会话不会清空旧工作的占用。独立 Agent 默认创建自己的监督域，应用跨 Agent 共享 supervisor、取消与回收事实。普通工具默认不设数字池，未退出的普通 Worker 隔离按 Thread；需要旧式跨 Agent 总量保护时由显式 `execution_capacity` 或库 `Runtime::new` 配置。Step 并行界限仍单独生效。

监督线程持有工作注册表、JoinHandle、结果发送端及 RAII 执行许可。工作启动前先完成注册；正常返回和 panic 都通知监督线程，由其 join 确认退出，释放普通许可后才投递最终结果；已确认启动的续接命令可先归还普通许可和投递可控身份，保留原 Worker 到实际退出。取消仅结束 Agent 的等待，不转移线程所有权；迟到结果投递失败记入有限累计计数，不能改写 History。snapshot 分开记录实际存活与普通准入，并记录已请求取消、已完成、迟到结果及 panic，不保存无界结果日志，也不向模型开放轮询工具。最后一个 Runtime 句柄释放后，已有工作持有的通知端让监督线程继续清理，所有工作退出且所有发送端释放后监督循环自行结束；应用进程退出不等待无限阻塞的系统调用。

短时 Mutex 只保护计数、取消令牌和独占状态，不跨工具执行或 join/await 持有。遗留工作阻止独占准入时返回 ToolExecutionConflict，容量不足返回 ToolExecutionCapacityExceeded。取消是协作式的，同步阻塞 I/O 无法保证立即退出。完整契约见 BEHAVIOR_CONTRACT 的并行调度条款。

递归查找、过滤、分页顺序与单次输出裁剪属于工具层；`src/tools/find_files.rs` 实现文件发现。Harness 通过 `ToolExecutor::specifications` 获取当次模型可见定义，通过 `execute(name, arguments)` 调用并原样记录 ToolResult；不识别具体工具名、分页字段或文件查询语义。工具使用建议保存在 ToolSpec 中，不写进通用循环。替换整套工具时，在组合入口注入新的 ToolExecutor，并保持仓库绑定及安全契约；无需修改 Turn/Step 与 Call/Output 流程。回归证据见 `tests/model_tool_specs.rs` 的替换工具测试。

### Patch复用与Turn差异

`crates/coding-patch`承接固定上游版本的补丁解析、匹配、应用delta和TurnDiffTracker算法，来源、许可证和必要适配由[UPSTREAM](../../crates/coding-patch/UPSTREAM.md)记录。组件仅接受注入的同步`PatchFileSystem`，没有默认宿主文件系统，不拥有CBA权限、工具注册、Agent循环或持久Thread；不依赖本机Codex源码路径或整个Codex执行服务。

`src/tools/editing.rs::EditingTools`由`with_file_editing`显式装配，拥有工具准入、`ControlledFileSystem`适配、结果裁剪及当前作用域的累计投影。输入先完整解析并拒绝未开放操作/越界目标，实际I/O委托`RepositoryEditAccess`；同步文件操作沿既有Worker/Exclusive执行，具体编辑名不进入Agent通用控制流。纯库默认只读不变，应用组合入口选择是否启用。

累计状态以Thread/Session/Turn身份归属，工作持有该作用域的独立引用；新Turn换投影，迟到旧工作不能改写新Turn。Tracker消费实际delta，预算、精度或前像连续性失效时释放精确内容并明确不可用，不停止合法编辑。它不观察所有Shell/外部写入，不成为文件备份或另一份持久事实。Call/Output仍保存本次编辑结果和有界累计快照，恢复不重放补丁或恢复内存执行现场。

`src/tui/patch_details.rs`只将同一结果投影为编辑摘要、单次/累计差异、精度及裁剪说明；未知结果保留通用工具详情。模型通过Output或`get_turn_diff`读取有界结果，界面不调用文件系统来补造差异。稳定行为与容量见[编辑契约](../contracts/EDITING_CONTRACT.md)，回归定位见[编辑能力](../capabilities/coding-edits.md)。

### `src/model/`

拥有：

- 模型请求和响应的内部契约；
- 供应商无关的 `TokenUsage`/`ModelSample` 契约，以及由具体 adapter 实现的可选请求 token 估算；Agent 不包含 tokenizer、chat template、模型名或 Provider usage 字段映射；
- 将供应商无关的基础instructions与规则`instruction_context`保持为ModelRequest的独立字段；规则在各协议中作为对话History之前的user上下文投影，不写回事实记录；
- 将History的WorldState宿主条目映射为Responses developer或Chat system，保持其历史位置；规范字节和目标请求估算包含实际渲染正文，不重复计入完整持久snapshot；
- 定义完整 ModelRequest 的供应商无关规范 JSON 字节计量，作为异常体积硬保护；该计量不声称等于任一 Provider tokenizer；
- 真实供应商适配器；
- Tool Calling 协议到内部 ResponseItem 的转换。
- 供应商调用身份的捕获、基本合法性检查和协议回传；供应商身份不替代内部 CallId。
- Provider 连接与读取空闲超时、认证、流式协议聚合和供应商错误分类。
- 将可安全区分的协议失败归一为低基数原因码；原始响应和诊断不得进入核心 Trace。

Model 不拥有 Turn 循环，也不决定工具是否获准执行。

协议库 `crates/responses-protocol` 负责 Responses 流事实一致性；模型适配器负责传输与领域映射；应用层负责配置、认证和运行实例装配。局部设计分别见[模型协议](model-protocols.md)与[模型接入](model-access.md)，两者均不拥有 Agent 循环或持久 Thread。

确定性 Model 替身属于 `tests/support/` 的测试设施，通过公开 `Model` 契约驱动离线回归；它不由 `src/model/`、公开库导出或生产 composition root 拥有。

### `src/history/`

拥有：

- 用户消息、助手消息、FunctionCall 和 FunctionCallOutput 等历史事实；
- 专用WorldState宿主事实及完整基线快照；不把它伪造成用户消息；
- 将一次模型响应中的多个 FunctionCall 原子保存为一个有序 FunctionCallBatch；
- 在 FunctionCall 中保存内部 CallId 与 ProviderCallId 的既定映射；
- Call/Output 因果一致性；
- 校验内部 CallId 的唯一性和引用关系，但不生成 CallId；
- Session 内的运行态 History 投影，包括显式 checkpoint 摘要这一非对话型替代上下文。

历史格式不能反向控制 Agent 生命周期，也不拥有某次模型请求的上下文选择策略。

历史相关责任分成两个层次：

- 持久 Thread store 追加领域事实、恢复元数据和 Thread 范围记录顺序，是恢复的唯一事实来源；
- Session history projector 校验日志并重建模型可见运行态，包括对 Interrupted Turn 和 CallOutcomeUnknown 的协议完整投影。

生命周期发起者负责决定何时创建或恢复 Thread、何时创建新 Session，以及何时提出新问题。当前只有JSONL存储实现；普通会话和子方恢复均复用`JsonlThreadStore::open`取得OS独占写权并执行固定的尾部修复政策，Agent仍决定运行中Turn的提交时机。出现第二种存储实现前不增加通用存储抽象。Trace继续是观察通道，不能作为恢复输入。

### `src/thread_store.rs`

拥有：

- JSONL Thread 日志的追加与 schema/全局序号校验；
- Repository Binding 描述和事实来源 Session/Turn/Step 作用域的持久化；
- 从已提交 Turn 重建新的 Session History 投影；
- 独立保留已接纳WorldState，即使所属Turn随后失败、取消或中断；checkpoint原子保存其完整重建状态，不采集当前来源；
- 恢复前重新绑定仓库并拒绝失效或错位目标。
- 暴露本次 `open` 实际执行的低敏感恢复事件，供 composition root 投影；这些事件不作为下次恢复输入。
- 在独占写权下追加 Turn 外显式或活跃 Turn 内自动 compaction checkpoint，校验覆盖边界并从最近 checkpoint 加后续事实重建模型投影；旧日志保持完整。自动路径坚持先持久化 checkpoint、再替换 Agent 运行态 History。

`JsonlThreadStore` 是文件、锁、append 和恢复写入的唯一所有者；内部 `thread_store::projection` 只做无 I/O 的 History 重建、恢复作用域校验和展示投影。投影模块不能取得文件句柄或决定修复写入策略。

`thread_store/read.rs`复用记录解析、作用域校验和展示投影，提供`ThreadReadHandle`、`ThreadDisplaySnapshot`及首条身份读取；显示快照不包含恢复校验用的虚拟修复后缀。writer在成功flush/sync后发布共享字节水位，句柄以该水位读取，不取得writer或锁的所有权；`same_writer`只比较水位发布源，供应用识别卸载/重建竞争。`Agent::thread_read_handle`和`SubagentRuntime::read_handle`只转交读取能力，不暴露Agent、写入器或执行控制。离线快照与活跃水位不能互换，行为边界见[只读展示契约](../contracts/PERSISTENCE_CONTRACT.md#只读展示快照)。

写入器只在整条记录完成写入、flush 和 sync_data 后重新交回 store；失败时用 `BufWriter::into_parts` 拆除缓冲，丢弃尚未写出的尾部并关闭写入句柄，保留独占锁到 store 释放。后续追加被拒绝，恢复仍由重新打开完成。测试专用 `thread_store::fault_injection` 在真实 BufWriter 下包装 File，注入一次性部分写入、flush、sync 错误；生产不引入动态存储接口、重试或后台 writer。

该模块在独占写权下修剪未形成完整 JSONL 记录的末尾字节，并为没有终态的旧 Turn 幂等追加 `CallOutcomeUnknown` 和 `Interrupted`。旧成对格式中尚未提交的 AssistantMessage 留在日志但不进入 History 投影；显式逐消息提交的助手事实独立于 Turn 终态，恢复时保留，见[持久恢复契约](../contracts/PERSISTENCE_CONTRACT.md)。显式 checkpoint 摘要由调用者提供并接受，store 不负责生成或判断摘要质量。该模块不持久化 Session 对象，也不恢复旧文件句柄、模型连接或工具执行现场。

### `src/local_data_root.rs`

`LocalDataRoot` 是不可变的应用本地目录布局类型，集中解析平台默认根并派生 `config.json`、`threads` 和 `logs`。组合入口一次解析并注入消费者；`new` 允许内部显式替换根，路径查询不创建目录、不读取配置、不迁移数据，也不引入全局可变单例。旧公开便利入口委托相同解析器，避免重复平台决策。

默认根为用户主目录下的`.cba`，Windows读取`USERPROFILE`，Unix读取`HOME`，运行时不探测或回退旧平台目录。目录计算不授予写入权限：`conversation_catalog`继续拥有workspace分区及规范化/只读仓库检查，`config_store`继续拥有配置和sidecar事务。显式配置路径独立于默认根，SIWC记录、模型状态和目录缓存继续跟随选定配置文件；凭据管理、Thread显式路径和身份作用域不迁入路径类型。一次性旧数据搬移由独立维护脚本负责，用法与边界见[本地数据指南](../guides/local-data.md)。

### 交互与组合入口：`src/main.rs`、`src/application_host.rs`、`src/tui.rs`、`src/conversation_catalog.rs`

`src/runtime_entry.rs`只拥有应用异步入口的线程与Tokio装配：在显式16 MiB线程内构造顶层Future、创建runtime并装箱后`block_on`，Tokio工作/阻塞线程沿同一预算；同步OS入口等待join并原样返回退出码或继续传播panic。Windows EXE的8 MiB预留由`.cargo/config.toml`按MSVC/GNU目标设置，非Windows不接收这些链接参数。`main.rs`先检查显式repo/resume互斥，再解析普通工作区或完整Thread ID。ID定位由会话目录层在LocalDataRoot的`threads`工作区分区直接根日志中跨工作区查找，返回目标路径和保存的RepositoryBinding；不递归子目录，不提供外部文件导入或路径fallback。日志保护范围、配置和正式启动共用已解析目标。随后统一装配ModelManagement、ModelRuntime、SessionFactory及受管TUI循环，不保留resume专用的Agent/工具清单；保留必要的Future装箱和既有取消归属。

拥有：

- CLI 参数和标准输入输出；
- 用户路径和问题转换为应用输入；
- 最终回答和错误的展示。
- 普通启动与按ID恢复在目标定位后共用受管界面，消费同一Agent结果及store报告的实际恢复动作；模型配置修复保留已定位目标，成功后沿软件内打开对话的公共路径准备。早期ask/trace命令及专属输出投影已退役，不复制执行或恢复逻辑。
- `tui` 的输入状态、当前Session对话投影、实时Trace/恢复时间线和本地工具详情展开；运行中输入区分当前Turn的Steer与下一Turn的Queue，下一Turn只在当前Turn终止后开始。
- 实践 0004 的 TUI 输入读取独立于运行中的工具调用；`Esc` 只提出当前 Turn 的取消请求，终态及 Call/Output 提交仍由 Agent 拥有。`Ctrl+C` 有有效选区时复制、无选区时退出 TUI，不向 Agent 伪造取消请求；持久 Thread 中的未完成 Turn 在下次打开时交由中断恢复。选择与后台剪贴板责任见[交互展示架构](interaction.md#selection-and-clipboard-ownership)。
- 应用托管会话目录的 workspace 分区、只读枚举和确认删除由 `conversation_catalog` 应用服务拥有；它复用 Thread store 的独占锁协调，但不把列表和删除变成持久 Thread 领域事件。
- `--resume`按完整ID定位应用受管根对话，定位失败、歧义或目标不可恢复均明确失败，不使用当前目录或文件路径兜底；`/new`与`/sessions`继续面向保存工作区对应的受管目录。Catalog原有路径校验继续限定标题、改名和删除的目录所有权，不因增加ID定位而放宽操作边界。
- 无参数 TUI 的空白态与 Session 切换由 composition root 编排；切换通过销毁旧 Agent 后恢复目标 Thread 创建新 Session，不在旧 Agent 中替换 History。

受管启动和恢复由 `application_host::StartupSession` 复用原工厂与目录装配；`SessionPort` 持有唯一 Agent、观测接收端和审批生命周期。TUI 投递请求、协作式轮询端口给出的 Turn future 并渲染，不再构造执行 future 或持有原始输入/审批句柄。取消控制读取当前 broker 的 Ask 状态；审批只接受与当前待答请求完整匹配的回复，执行权仍由 broker 决定。丢弃活动 future 清理路由而不提交取消；显式 Escape 走原取消链。

每次进入受管 Session 用独立事件流与首个 Turn 之前的一次恢复快照，避免先前记录重复作为实时事件；不支持运行中重订阅或持久化游标。保留顺序事实通道、可合并且节流的内容预览和有限批次消费；批次限制不是事实队列的容量限制。

CLI/TUI 不直接操作 History 或 Tool Handler，不保存不可重建的重复领域状态。TUI 的屏幕模型只是当前进程中的展示投影，观察通道关闭或渲染失败不反向改变 Agent 结果。

输入副本、显示分组、终端与托管会话元数据的详细所有权见[交互展示架构](interaction.md)。客户端协调只在旧执行完成后启动下一轮，不接管 Agent 的循环或持久事实。

### 国际化与应用偏好

`src/i18n/` 拥有不可变语言注册表、Fluent资源、生成的类型化消息工厂及显式 `LocaleSnapshot`。`Text` 表达原始数据、待解析消息和独立行列表；领域错误提供消息投影，不持有全局语言，也不从译文反推状态。`locales/*.schema.json` 由 `build.rs` 校验并生成工厂，语言资源独立于业务控制流。

`src/application_settings/` 拥有启动来源选择、平台系统语言检测与用户级 `settings.json`；锁、版本比较和共享原子替换机制负责先保存后发布。它不依赖模型配置、目标仓库或Thread。TUI保存语言快照，切换只使布局失效，不写回对话源文。设置模态的事件确认先于下一事件取消判定，避免快速Esc误取消后台任务。入口与测试见[国际化能力](../capabilities/internationalization.md)。

### `src/usage.rs`

拥有已接受模型样本的供应方无关计量值、实际模型身份和纯累计规则。`agent/model_sampling.rs`在响应规范化成功后先通过ThreadStore保存计量，再发布实时观察；组合根为Agent注入冻结的服务/模型身份。`thread_store`拥有计量JSONL事实、请求身份唯一性及完整日志统计恢复，checkpoint不裁剪统计。`RestoredSessionView.usage`将恢复快照交给TUI；TUI只显示快照并以同一累计规则接纳当前主Session的新样本，不读取日志、不重放历史Trace。该模块不拥有模型History、缓存服务或计费价格。

## Dependency direction

```text
interface
    ↓
agent ─────→ model contract
  │ ├──────→ history contract
  │ ├──────→ thread store
  │ └──────→ ToolExecutor contract ← ToolRegistry / replaceable tools
  │                                      ↓
  └────────→ repository binding/read capabilities

model adapters、history implementations、tool handlers
由 composition root 组装，不反向拥有 agent。
```

组合入口装配服务并管理应用资源寿命；客户端展示、终端生命周期与取消后重提的具体协作见[交互展示架构](interaction.md)。

## Lifecycle model

```text
Thread：长期研究身份
└─ Session：当前进程运行体 + Repository Binding + 服务
   └─ Turn：一次代码问题
      └─ Step：一次模型请求快照
         └─ FunctionCall：该次决策产生的行动
```

Session 可以跨多个 Turn；一个 Turn 可以经历多个 Step；一个 Step 可以产生多个 FunctionCall。工具批次可有界并行，完成观察与模型历史顺序分离；模型采样本身仍在整个批次收口后串行推进。

## Sources of truth

| 事实 | 唯一所有者 |
| --- | --- |
| 允许读取的根目录和路径规则 | repository |
| Turn/Step 生命周期 | agent |
| ModelRequest 的上下文计量与自动压缩决策 | model adapter 回传 Provider usage 并可实现本 Provider 的请求 token 估算；agent 只消费统一 token 契约，以 observed usage 锚点加估算增量判断阈值，并执行一次压缩、replacement 校验、checkpoint 与 token/字节双门禁；composition root 提供模型 profile；通用层不依赖 DeepSeek |
| replacement history 生成 | compactor；只返回候选摘要，不拥有 History、持久化或 Turn 终态 |
| 工具批次执行与并行上限 | agent |
| 已中止工具的遗留执行、清理和容量占用 | 工具执行层；agent 决定新 Call 是否开始及其 Output/Turn 终态 |
| 内部 CallId 的生成 | agent |
| ProviderCallId 的捕获与协议回传 | model |
| 内部 CallId 与 ProviderCallId 的既定映射 | history 中的 FunctionCall；由 agent 写入 |
| 工具身份、Schema 和 Handler | tools |
| 稳定 Agent instructions 与当前 ModelRequest 的组装 | agent |
| 宿主状态分区比较与渲染 | world_state；原来源拥有采集，agent拥有接纳时机，History保存保留基线 |
| 全局/项目规则发现、读取预算及来源快照 | project_instructions；应用组合根选择来源并安排父子继承 |
| 规则快照的user角色编码与目标请求计量 | model；不成为History或持久Thread事实 |
| 对话、Call 和 Output 的完整事实 | history |
| 跨进程 Thread 事实、全局记录顺序和恢复投影 | thread store；agent 决定写入时机 |
| compaction checkpoint 的耐久追加、边界校验和恢复投影 | thread store；调用者提供并接受完整摘要 |
| 模型协议转换和供应商调用身份 | model |
| 模型失败大类、协议原因码与原始诊断 | model；Agent 只把安全大类和原因码投影到 Trace |
| Provider 连接/读取空闲超时 | model adapter |
| 单次模型请求总期限与等待观察阈值 | agent；由 composition root 显式配置 |
| Call/Output 历史关系 | history |
| 执行事件的产生顺序 | agent |
| 进程内观察投影的接收、缓存与渲染 | interface；agent 只按已发生顺序发布，不等待其确认 |
| ThreadId/SessionId 的提供 | 创建或恢复相应生命周期的 composition root 或后续生命周期管理器；不是用户、Model 或远程 Provider，Agent 只校验并持有 |
| TurnId/StepId/EventSequence 的生成 | agent；分别按 Session、Turn、Session 作用域递增 |
| CLI 表现 | interface |

重复状态只允许是可重建投影，不得形成两个可独立修改的事实来源。

核心 Trace 的密度按控制面状态转换约束，而不是按底层活动量增长：Model 请求/结果、Call、工具执行和 History 写入形成事件；token、SSE chunk、文件行与扫描项不形成核心事件。TUI工具详情是本地、显式展开的运行投影，不扩大核心 Trace；高频遥测以后由独立 metrics 或采样诊断承担，避免改变审计轨迹的语义与容量模型。

## Why an independent project

CodebaseAgent 不加入 Codex workspace：

- 可以用最小实现观察通用语义，不被生产工程细节支配；
- 可以读取任意仓库，包括 Codex，而不形成循环依赖；
- 早期设计可以自由重写；
- 后续比较基于行为，不基于复制函数名。

## Deferred variation points

以下为按真实需求扩展的变化维度，不是自动启动的实施清单；启动条件归 STATUS：

- 额外供应商与协议能力；现有 SDK/Custom/SIWC 接入由 model-services 体系承担；
- SQLite 或其他 Thread store 实现；当前只有 JSONL 消费者，不先抽象通用存储接口；
- OpenTelemetry 或其他外部遥测后端；现有 tracing 本地日志与进程内观察分别按日志契约及运行时边界维护；
- Git、CodeGraph、LSP、AST 和编译数据库；
- 通用客户端平台、Desktop、IDE 或 Server；现有本地TUI与普通受管协作入口不构成这些扩展；
- 递归协作、远程调度、可靠跨重启邮箱与自动重放；已实现的直接子方协作由本页Subagent运行时与应用适配节拥有，不属于待实现项。
- 系统化摘要质量判断和更复杂的上下文选择策略。

只有出现第二个真实实现或当前实现造成明确耦合时，才为这些变化增加更复杂的抽象。
