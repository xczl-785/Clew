# Architecture

## Architectural goal

结构首先保护三类行为：

1. 仓库访问始终受 Repository Binding 限制；
2. 模型—工具循环的状态、因果关系和结束条件可测试；
3. CLI、模型供应商、存储和仓库增强能力可以替换，而不重写核心语义。

第一版采用单一 Rust package。目录表示责任边界，不提前拆成多个 crate。

## Module ownership

### `src/logging/`

`tracing` 的 span/event 是运行日志入口；专用 subscriber Layer 投影允许字段并通过有界队列交给后台 Store。Store 只拥有日志文件轮转、跨进程锁、容量预算与清理，日志 guard 由 main 持有至退出。日志不依赖配置文件成功加载，不拥有领域状态，也不把 UI 观察正文序列化。初始化安全校验使用该命令的只读仓库根；无法识别根时停用日志，业务路径继续。具体规则见[日志契约](LOGGING_CONTRACT.md)。

### `src/agent/`

拥有：

- Thread、Session、Turn 和 Step 的生命周期；
- `run_turn` 主循环；
- 每个 Step 的 ModelRequest 快照组装；
- 拥有稳定的代码理解 instructions，并在每个 Step 将 instructions、当前 History 投影和 ToolSpec 组装为 ModelRequest；
- 继续、完成、失败和取消的判断；
- 实践 0004 的取消与尝试策略：界面只发出请求，Agent 决定模型、压缩、工具调用和持久事实的停止与提交边界；将调用中止、底层执行结果未确认、未启动跳过与崩溃恢复区分开，不复用非控制型 RunObserver 作为取消入口；
- 每个 Step 的完整 ModelRequest 容量准入；Agent 使用供应商无关的 token window、输出预留和自动压缩阈值作控制面判断，并以最近一次 Provider 实测 input usage 加后续请求估算增量形成 hybrid 计量；`src/agent/context_limit.rs` 的规范字节门禁只保留为异常请求体安全兜底；composition root 显式配置两类上限；不设置模型请求数或工具调用总次数门禁；
- `compaction` 提供 Compactor 单次尝试契约与 `ModelCompactor`；后者以独立 Model 实例读取当前请求上下文、追加内置 Codex 压缩 prompt、移除工具并只接受最终文本，保留结构化模型错误但不自行重试。Agent 的 `sample_compactor` 用现有请求计时与重试配置管理候选返回前的尝试，独立于 Step 采样计时；replacement 校验、checkpoint 持久化和运行态 History 替换仍在 `run_turn` 中，均不进入重试循环；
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

`Agent` 是 Turn 生命周期的单一所有者，`run_turn` 只编排内部阶段。模型请求准备、成功终态提交、Call batch 提交和工具 Output 提交由私有阶段函数表达，不为这些阶段建立可独立漂移的 service 所有者。提交阶段保持“候选 History 校验、持久化、运行态应用”的顺序。

`agent/turn_input.rs` 提供绑定单个 Agent 实例的 `TurnInputHandle`，短时互斥只保护活动 Turn 的输入准入、提交身份集合与待消费顺序，不跨模型/工具等待持锁。`ActiveTurnInput` 随执行作用域退出清理登记，句柄不能写 History 或自行启动执行。`run_turn_input` 拥有启动与外层收尾，`run_turn_steps` 复用原模型—工具循环；严格输入只在显式 `run_turn_with_steering` 入口启用，原 `run_turn`/`run_turn_with_cancellation` 保持单问题兼容行为。

可 Steer 路径按消息提交完整助手回复，随后决定是否继续同一 Turn；消息持久化成功后发布 `UserMessageRecorded` / `AssistantMessageCommitted` 观察事件。`TurnFinishing` 表达采样结束进入收尾，不是关闭准入或模型已读证明；终态提交前关闭准入并处理剩余输入。观察投递仍不决定持久成功，回执事件含正文，不进入低敏感 Trace/日志。客户端待发队列与这些运行时输入是不同责任，TUI 接入另按当前阶段推进。

不拥有具体文件读取、模型 HTTP 或 CLI 渲染。

### `src/repository/`

拥有：

- Repository Binding 的创建，以及“根目录存在且是目录”的准入检查；
- 根目录一次性规范化、工具相对路径解析、符号链接解析后的根内复验；
- 文件元信息、编码和大小限制；
- 工具可复用的底层只读操作。

这是路径安全的唯一事实来源。各个工具不得自行实现不同的根目录判断。

### `src/tools/`

拥有：

- ToolSpec、参数 Schema 和本地 Shared/Exclusive 能力声明；未声明默认 Exclusive。能力不是模型参数，不发送给 Provider 让模型决定准入；四个仓库只读工具声明 Shared；
- ToolRegistry；
- 参数解析和 Handler 分发；
- `list_files`、`find_files`、`search_text`、`read_file` 的行为适配；
- 把成功或失败转换成模型可见 Tool Output。

文件工具依赖 repository 能力，但不绕过它直接访问任意系统路径。实践 0004 的执行边界须能向 Agent 报告真实完成或调用中止；若中止后底层只读工作仍可能运行，执行层负责保持该工作的隔离、生命周期归属和有限执行容量，不得让晚到结果改写 Agent 已提交的 Output。新 Turn 不因遗留工作未退出而被拒绝；容量耗尽时新工具调用须及时报告稳定失败。具体中断手段按工具能力选择，不把一种底层机制伪装为所有工具的终止保证。

`tools/execution.rs::ToolExecutionRuntime` 拥有一个执行域。应用组合根创建它，托管 TUI 在会话循环之外持有它，每个新 Agent 注入同一实例的 clone，因此 /new 和切换会话不会清空旧工作的占用。独立 Agent 默认创建自己的执行域，容量为 max(2, 批次上限)；显式注入时容量由 Runtime::new 指定，批次上限仍单独生效。库调用者若需要跨 Agent 总量限制，必须共享该实例。

监督线程持有工作注册表、JoinHandle、结果发送端及 RAII 执行许可。工作启动前先完成注册；正常返回和 panic 都通知监督线程，由其 join 确认退出，释放许可后才投递一次性结果。取消仅结束 Agent 的等待，不转移线程所有权；迟到结果投递失败记入有限累计计数，不能改写 History。snapshot 区分尚未退出、已请求取消、已完成、迟到结果及 panic，不保存无界结果日志，也不向模型开放轮询工具。最后一个 Runtime 句柄释放后，已有工作持有的通知端让监督线程继续清理，所有工作退出且所有发送端释放后监督循环自行结束；应用进程退出不等待无限阻塞的系统调用。

短时 Mutex 只保护计数、取消令牌和独占状态，不跨工具执行或 join/await 持有。遗留工作阻止独占准入时返回 ToolExecutionConflict，容量不足返回 ToolExecutionCapacityExceeded。取消是协作式的，同步阻塞 I/O 无法保证立即退出。完整契约见 BEHAVIOR_CONTRACT 的并行调度条款。

递归查找、过滤、分页顺序与单次输出裁剪属于工具层；`src/tools/find_files.rs` 实现文件发现。Harness 通过 `ToolExecutor::specifications` 获取当次模型可见定义，通过 `execute(name, arguments)` 调用并原样记录 ToolResult；不识别具体工具名、分页字段或文件查询语义。工具使用建议保存在 ToolSpec 中，不写进通用循环。替换整套工具时，在组合入口注入新的 ToolExecutor，并保持仓库绑定及安全契约；无需修改 Turn/Step 与 Call/Output 流程。回归证据见 `tests/model_tool_specs.rs` 的替换工具测试。

### `src/model/`

`crates/responses-protocol`拥有唯一Responses流状态及两种固定模式：`ResponsesOff`保留完整终态权威、可省略增量item ID及既有指定字段一致性检查；`Native`保留严格原生身份、完整done项比较及空终态按真实连续done项收尾。公开面为`Session`、`Mode`、`Error`和完整响应校验函数`validate_complete_response`。模式在创建Session时固定，无独立开关组合、回调注册或应用依赖。两种模式共用项记录、参数/正文增量核对、终态和EOF处理；库只返回原始JSON，不派生领域回答/工具批次，不拥有网络、认证、重试、History或执行。Pi转换基线只保留在独立移植实验，生产无兼容特性、请求转换器、JS JSON、快照、参数修复或费用计算。

生产模型在`ProductionModel`枚举处按接入方式分流。SIWC的`src/model/siwc.rs`拥有请求策略、HTTP与错误分类，`siwc/stream.rs`选择Native模式并把原始回复交给`responses_state`准入；普通Custom Responses的`model/responses.rs`选择ResponsesOff模式，保留原请求及正文/工具结果映射。OpenAI固定接入同样使用Session的ResponsesOff模式与完整终态映射；固定接入的HTTP请求和错误分类由sdk_stream拥有。SDK和SIWC各自保持原错误分类；SSE字节分帧仍由`chat_wire`共享，负责字节边界而不解释协议。

`responses_state`与`history::ResponsesReplyState`继续拥有原生字段、namespace/phase、调用批次、最终回答和持久回放作用域准入。这不是第二套流状态：协议库证明流事实一致，领域层证明这些事实可作为本地History和工具意图；领域校验也服务于离线恢复，不能因网络已校验就移除。SIWC请求仍由应用从合法History组装，普通API/Custom继续采用既有Off能力范围，不因共用底层而开放思考或接纳SIWC特有结束格式。

账号授权仍由`src/siwc_auth.rs`拥有OAuth/OIDC、注册身份、DPAPI记录和串行轮换；应用`siwc_management`拥有异步账号任务与低敏感UI投影，`model_management`接纳配置绑定和目录资料。配置只传注册引用，运行快照冻结账号绑定但不冻结短期access token；网络不放入渲染循环。

`src/http_client.rs`拥有公共HTTP代理配置，所有生产授权/模型/目录客户端使用同一构造入口；Windows系统设置和环境变量只在客户端创建时读取，不写进模型配置或注册记录。路由保留系统/环境来源，使绕过规则不跨来源误用；标准NO_PROXY解析复用已有底层网络库的公共matcher，业务模块不各自实现代理策略。

拥有：

- 模型请求和响应的内部契约；
- 供应商无关的 `TokenUsage`/`ModelSample` 契约，以及由具体 adapter 实现的可选请求 token 估算；Agent 不包含 tokenizer、chat template、模型名或 Provider usage 字段映射；
- 将供应商无关 instructions 保持为 ModelRequest 的独立字段；
- 定义完整 ModelRequest 的供应商无关规范 JSON 字节计量，作为异常体积硬保护；该计量不声称等于任一 Provider tokenizer；
- 真实供应商适配器；
- Tool Calling 协议到内部 ResponseItem 的转换。
- 供应商调用身份的捕获、基本合法性检查和协议回传；供应商身份不替代内部 CallId。
- Provider 连接与读取空闲超时、认证、流式协议聚合和供应商错误分类。
- 将可安全区分的协议失败归一为低基数原因码；原始响应和诊断不得进入核心 Trace。

Model 不拥有 Turn 循环，也不决定工具是否获准执行。

`app_config::ModelPresentation`以独立名称与typed思考策略表达界面投影；root/manager发布真实当前实例投影，TUI不拆身份字符串。顶部容量继续来自现有ContextGauge，短身份放状态条右侧，诊断身份保留在F3，观察控件使用同一绘制坐标处理点击。

应用层`app_config`拥有可序列化服务/profile文档、选择与校验；`config_store`拥有唯一选定文件的读取版本、跨实例写锁、提交和备份恢复。`credentials`是认证存取边界，Windows实现直接复用Credential Manager；环境来源与本机引用独立，不定义厂商流程。新密钥提交由配置所有者协调，失败仅清理新引用，不覆盖旧密钥。配置所有者不持有Agent或Thread，界面通过应用命令编辑同一文档。

`model_management`拥有配置命令、文件接受状态、表单版本检查和服务影响校验；`SaveProvider`通过内部保存事务提交配置与凭据，SDK目录的后台取得与缺失profile补齐由该owner完成，不依赖弹窗存活。当前选择字段仅是组合入口发布的投影。`tui/model_selector`拥有日常搜索、分组、模型/思考选择及版本化候选；`tui/provider_configuration`拥有SDK/Custom分类入口、精简表单、数字默认提示、草稿测试按钮与保存关闭，并定义自己的页面动作。`tui/model_management`仅协调互斥的选择与配置视图，不持有旧管理列表、参数表单或跨入口返回状态；配置文件修复子页拥有打开、重载、恢复、新建的导航、确认与滚动，返回时保留原Provider草稿。旧服务向导和高级参数界面退役，设置文件的高级语义保留。页面调用应用命令，不直接写文件或调用凭据设施。选择与配置各自关闭回对话，普通保存不释放Session；缺配置或坏配置可用独立于Agent的修复界面。模型应用由组合入口处理，历史与共享执行域仍由既有所有者拥有。

`model_runtime`拥有当前选择、冻结`ModelSnapshot`、同Thread候选装配及失败回退；`SessionFactory`复用Thread恢复并注入原工具执行域。快照携带`ProductionModelConfig`及一次解析的认证，克隆给主推理与压缩实例，整个Turn保持同一快照；恢复失败保留研究身份。管理层持有当前选择投影，不另持活跃Agent。

历史准入由model产生`ModelErrorReason`，装配层以`SessionPreparationError`保留安全原因码，不把原始模型诊断交给界面。`ModelSelectionError`表达候选拒绝、恢复成功或双重失败，经过组合入口与TUI选择反馈保持类型，显示时才转换为文案；错误类型不另建模型切换状态机。

`model_probe`提供正式生产模型的固定问题探针；当前配置入口仅使用Custom草稿测试，不绑定仓库或持久化研究Thread，取消与Turn结束复用Agent。`model_management`持有草稿验证任务及进程内结果，`ProbeProvider`携带草稿revision，核对文件版本与认证快照；新key只在内存中准备模型，不提前写凭据。界面修改或取消使草稿结果失效，不将测试状态写入配置或改变当前模型。旧已保存profile的测试任务、结果投影和高级能力刷新入口退役，思考选项仍依据有效配置与SDK目录元数据派生。

`model/failure_facts`表达有界HTTP状态和稳定transport类别，适配器将其附在现有`ModelError`；Agent保留至实时`TurnError`，不改变kind/reason、重试或持久失败事实。应用层`access_diagnostics`仅根据这些安全事实、操作类型及已确认官方接入作用域生成提示，不保存raw endpoint/body/message；SDK覆盖地址与Custom使用通用语义。TUI作用域由真实运行模型发布，草稿探针由冻结snapshot取得，目录由冻结CatalogScope取得，不从identity或模型名字猜厂商。页面只呈现提示，配置事务、模型资料补全和自动修复不归此模块。

`config_store`在配置提交和恢复的真实失败点生成`ConfigStoreError`，保持原锁、版本、备份与凭据回滚顺序，附加清理失败标记。`model_management`将其映射为`ManagementError`；共享确认以独立variant表达本次提交被确认前置条件拒绝，其他失败携带可信类别与安全消息，不用字符串反推类型。Provider及文件页按各自操作追加修复提示，Provider用草稿revision管理保存失败的展示优先级和页内反馈滚动。`provider_configuration::Form`统一登记实际编辑，同步清除共享确认并推进revision；影响模型计算与配置版本检查仍归管理owner。只读load/path及可重建资料边界按需保留原String接口，不为形式统一重写全部存储层。

`model::reasoning`拥有Chat思考策略、显式方言声明及接收校验，历史准入委托统一请求投影；生产适配器负责捕获明文状态；`history::AssistantState`将状态附着在完整助手消息或工具批次，Agent与Thread store沿原提交路径原子保存、恢复，不另建思考日志。容量计量包含状态，Trace不承载其正文。`model_catalog`拥有无需完整profile的目录请求与严格rich/id-only解析；`model_capabilities`拥有模型effort元数据规则；管理层按接入类型、端点、模型、协议与认证快照缓存并拒绝过期结果，界面显示来源，不把SDK枚举当作厂商能力。目录缓存与工作思考偏好由管理owner持有；`model_memory`只拥有可重建序列化资料及带随机盐的SHA256作用域指纹，不持有明文认证。`config_store`读取/提交独立sidecar，复用配置锁、来源及缓存版本与路径保护，不将cache当设置文档或Thread事实。只有root选择成功分支用实际冻结快照提交偏好，普通current投影发布不写；托管启动按显式profile、显式默认、最后有效工作profile的顺序，并恢复该模型有效偏好；last与偏好同批提交，普通current发布不写。文件原reasoning更新使旧偏好失效，数据损坏/存储失败提示并降级，不改启动默认。目录不持有Agent或研究Thread。

`model::production`用直接枚举`ProductionModel`实现统一Model契约，分发到自定义`ConfiguredModel`或专项`SdkModel`；接入类型与协议分开，不按模型名猜厂商。`SdkProvider`限定OpenAI、DeepSeek与MiMo，既有SDK配置名称保持兼容，推理HTTP由工程的sdk_stream承接。所有采样入口统一单次原始SSE请求，完整返回入口委托空正文观察者；不再调用genai客户端。共享chat转换仍使用genai消息/工具类型，固定请求映射复用其ModelName、ReasoningEffort与Usage类型；依赖版本不变。冻结认证不读厂商环境回退，Chat选择SdkStrict准入，Custom维持原兼容策略，不增加另一Harness。

OpenAI固定接入复用Responses Session与project_response，对原始SSE的完整成功终态及全部output校验，不使用genai规范化视图。工具前助手文字附在同一批次的AssistantState，沿原提交/持久化/恢复路径回传。模型目录投影按profile协议分别检查Chat/Responses证据，旧cache新增字段缺失时保持未知。

过程回复由模型适配层按正文与 phase 区分，`history::AssistantState` 统一提供有稳定身份的展示投影；Agent 在提交成功后发布 `AssistantProcessMessageCommitted`，Thread 恢复投影生成对应 `AssistantProcessMessage`。TUI 将其作为工作组中的 Markdown 节点，与工具共享组级折叠及阅读锚点，最终回答仍是独立记录。过程消息不另建业务生命周期、不复制 History，也不通过 Trace 携带正文。

过程流式复用 Responses Session 的解析状态和独立 ModelContentObserver，明确 commentary 与最终正文候选分别投影；适配器提供消息身份，Agent 加执行尝试作用域，TUI 更新预览并消费提交回执原位确认。快照可合并，生命周期事实保持有序；工具到达不能撤回已明确的 commentary。单条供应商消息完成不能代替整次响应接受与持久提交，预览/Audit 不是 Thread 事实。Chat 无明确 phase 时保持完整响应后的既有过程投影。

执行耗时由 Agent 的 Turn 生命周期计量，成功终态持有可选时长并经实时/恢复投影交给 TUI；显示层只负责将时长附到本 Turn 最后一条最终回答及中文格式化。它不进入模型正文或 History，也不由终端刷新频率、文件修改时间或单个模型请求的耗时推算。

SIWC接入的离线基础与普通OpenAI SDK能力分开：`history::ResponsesReplyState`拥有不可变、已校验的有序原生回复及回放作用域，私有保存原生JSON以保留已支持字段，不能通过任意JSON修改绕过校验；`model::responses_state`拥有显式completed回复接受与History回放。Agent在归一化/提交前核对状态与领域响应，Thread store同事件保存并完整验证后恢复；调用快照仅为协议续接表示，Registry与Call/Output仍是执行真相。原Chat表达维持独立。`model::history_projection`拥有无I/O、不可持久化的目标请求表示，集中校验源状态/工具因果、提取全部受支持的文字/思考/工具记录，按目标scope逐段复用原生状态或生成可移植表示；工具编号碰撞只在请求中成对重映射。Chat、Responses-Off与SIWC共享该投影，接收侧严格验证保持独立。ModelCompactor校验源事实后交当前目标编码；含原生状态的自动压缩沿既有new_context checkpoint，普通Chat无原生状态保持原语义。

`ConfiguredModel`与SDK使用共享`model::history_projection`读取历史，按显式协议选择私有`model::chat_wire`或`model::responses`编码；普通Responses发送不再经过Chat中间消息。自定义Chat保留完整SSE工具批次；Responses以完整completed output为权威，检查增量一致性并拒绝不完整终态。SDK与自定义适配器都只拥有传输、协议转换和错误分类，不拥有执行、重试或历史真相，不引入远端会话状态。应用主模型、压缩与独立验证统一用ProductionModel；通用诊断示例仍直接使用ConfiguredModel。旧DeepSeek包装与CLI不恢复，专项以新接入类型存在。认证、容量和协议规则见模型服务契约。

确定性 Model 替身属于 `tests/support/` 的测试设施，通过公开 `Model` 契约驱动离线回归；它不由 `src/model/`、公开库导出或生产 composition root 拥有。

`model_metadata`拥有字段级三态证据及当前文本Agent适用性投影：实际资料留在目录，精确官方SDK端点/ID的资料只补缺，来源带URL和核对日期，不制造发现成员或账号权限。管理层用投影决定是否补缺工作profile以及拒绝新候选；当前运行实例仍归运行owner，不因资料变化强停。`model_budget`拥有服务容量资料投影与新profile初始预算规则；上限不直接写成请求预算，旧profile不迁移。选择器只呈现预算/上限和各自来源，保留原三字段详情及错误优先级。

目录资料更新时间由管理owner在成功接受同作用域快照时生成，`model_memory::Catalog`以可缺失字段持久化，界面仅呈现相对时间；旧cache不补造时刻。目录完成任务在同一owned队列中接受，只有成功补profile事务可返回自己的前后版本，传播到同原版本的未完成任务；外部重载与凭据/端点变化不能产生这种推进。选择器决定SDK刷新目标，获取任务不依赖弹窗存活，同服务被新配置取代时取消旧任务。

`model_catalog`拥有身份失败与字段问题的区分、有界`CatalogField`/`FieldIssueKind`及alias、模态、展示名校验；`model_capabilities`拥有partial effort的档位/默认校验。实际问题附在目录并缓存，损坏字段只阻断对应官网补缺；`model_metadata`派生实际与精确官网参考的差异，复用单一effort参考，不把差异写回实际资料。管理层保护旧profile，只跳过不可初始化成员；选择器逐项呈现问题及目录时间，不持有另一份模型资料或业务配置。

### `src/history/`

拥有：

- 用户消息、助手消息、FunctionCall 和 FunctionCallOutput 等历史事实；
- 将一次模型响应中的多个 FunctionCall 原子保存为一个有序 FunctionCallBatch；
- 在 FunctionCall 中保存内部 CallId 与 ProviderCallId 的既定映射；
- Call/Output 因果一致性；
- 校验内部 CallId 的唯一性和引用关系，但不生成 CallId；
- Session 内的运行态 History 投影，包括显式 checkpoint 摘要这一非对话型替代上下文。

历史格式不能反向控制 Agent 生命周期，也不拥有某次模型请求的上下文选择策略。

M3 将历史相关责任分成两个层次：

- 持久 Thread store 追加领域事实、恢复元数据和 Thread 范围记录顺序，是恢复的唯一事实来源；
- Session history projector 校验日志并重建模型可见运行态，包括对 Interrupted Turn 和 CallOutcomeUnknown 的协议完整投影。

生命周期发起者负责决定何时创建或恢复 Thread、何时创建新 Session，以及何时提出新问题。当前只有一个 JSONL 实现和一个真实消费者，因此 `JsonlThreadStore::open` 作为恢复组合边界，代调用者取得 OS 独占写权并执行已经固定的尾部修复政策；Agent 仍决定运行中 Turn 的提交时机。出现第二种存储实现前不为机制与恢复服务增加空抽象。Trace 继续是观察通道，不能作为恢复输入。

### `src/thread_store.rs`

拥有：

- JSONL Thread 日志的追加与 schema/全局序号校验；
- Repository Binding 描述和事实来源 Session/Turn/Step 作用域的持久化；
- 从已提交 Turn 重建新的 Session History 投影；
- 恢复前重新绑定仓库并拒绝失效或错位目标。
- 暴露本次 `open` 实际执行的低敏感恢复事件，供 composition root 投影；这些事件不作为下次恢复输入。
- 在独占写权下追加 Turn 外显式或活跃 Turn 内自动 compaction checkpoint，校验覆盖边界并从最近 checkpoint 加后续事实重建模型投影；旧日志保持完整。自动路径坚持先持久化 checkpoint、再替换 Agent 运行态 History。

`JsonlThreadStore` 是文件、锁、append 和恢复写入的唯一所有者；内部 `thread_store::projection` 只做无 I/O 的 History 重建、恢复作用域校验和展示投影。投影模块不能取得文件句柄或决定修复写入策略。

该模块在独占写权下修剪未形成完整 JSONL 记录的末尾字节，并为没有终态的旧 Turn 幂等追加 `CallOutcomeUnknown` 和 `Interrupted`。未提交 AssistantMessage 留在日志中但不进入 History 投影。显式 checkpoint 摘要由调用者提供并接受，store 不负责生成或判断摘要质量。该模块不持久化 Session 对象，也不恢复旧文件句柄、模型连接或工具执行现场。

### `src/local_data_root.rs`

`LocalDataRoot` 是不可变的应用本地目录布局类型，集中解析平台默认根并派生 `config.json`、`threads` 和 `logs`。组合入口一次解析并注入消费者；`new` 允许内部显式替换根，路径查询不创建目录、不读取配置、不迁移数据，也不引入全局可变单例。旧公开便利入口委托相同解析器，避免重复平台决策。

目录计算不授予写入权限：`conversation_catalog` 继续拥有 workspace 分区及规范化/只读仓库检查，`config_store` 继续拥有配置和 sidecar 事务。显式配置路径独立于默认根，SIWC 记录与模型记忆继续跟随选定配置文件；凭据管理、Thread 显式路径和身份作用域不迁入路径类型。未来换根的数据发现与迁移另行设计。

### 交互与组合入口：`src/main.rs`、`src/tui.rs`、`src/conversation_catalog.rs`

拥有：

- CLI 参数和标准输入输出；
- 用户路径和问题转换为应用输入；
- 最终回答和错误的展示。
- `ask` 用户视图和 `trace` 操作者视图的分离；两者消费同一 Agent 结果，`trace --resume` 还投影 store 报告的实际恢复动作，不复制执行或恢复逻辑。
- M4.0 `tui` 的输入状态、当前 Session 对话投影、实时 Trace/恢复时间线和本地工具详情展开；界面只在前一 Turn 终止后提交下一问题。
- 实践 0004 的 TUI 输入读取独立于运行中的工具调用；`Esc` 只提出当前 Turn 的取消请求，终态及 Call/Output 提交仍由 Agent 拥有。`Ctrl+C` 退出 TUI，不向 Agent 伪造取消请求；持久 Thread 中的未完成 Turn 在下次打开时交由中断恢复。
- 应用托管会话目录的 workspace 分区、只读枚举和确认删除由 `conversation_catalog` 应用服务拥有；它复用 Thread store 的独占锁协调，但不把列表和删除变成持久 Thread 领域事件。
- 无参数 TUI 的空白态与 Session 切换由 composition root 编排；切换通过销毁旧 Agent 后恢复目标 Thread 创建新 Session，不在旧 Agent 中替换 History。

CLI/TUI 不直接操作 History 或 Tool Handler，不保存不可重建的重复领域状态。TUI 的屏幕模型只是当前进程中的展示投影，观察通道关闭或渲染失败不反向改变 Agent 结果。

`tui/pending_inputs.rs` 拥有客户端输入身份、待确认/拒绝副本、有限重试预算与普通 Queue；这些副本不等于持久对话。`tui/steering.rs` 将准入拒绝映射为保留或后续提交，并按记录回执更新展示；助手提交与预览槽分离。`tui.rs::run_loop` 继续拥有唯一 Agent future，仅在旧 future 返回并处理已到回执后串行启动下一项，运行中通过独立输入句柄提交。客户端不直接改 History，也不复制模型循环。正常入口的开放与中断协调按 STATUS 阶段门禁推进。

界面反馈按操作所有者组织：会话弹窗持有会话操作失败与确认提示，模型/配置管理页面投影配置问题，输入区域持有发送与命令错误；应用组合根跨界面重建传递的结果也按这些归属处理。运行事实仍只有 RunActivity 投影，不借通用 status 字符串或文案前缀控制显隐、颜色。左下角通用状态文本移除，成功操作优先由实际界面状态表达；不引入全局通知队列，也不以日志作为界面反馈的来源。

`ConversationCatalog`拥有会话列表的自定义标题，单独保存在应用数据目录的`<thread-id>.title.json`中，不写入Thread事件或Provider消息。TUI只管理编辑草稿与候选路径；保存成功后重新投影列表，沿用原JSONL修改时间排序。标题写入采用同目录临时文件、sync和原子替换；独立的元数据锁串行化改名与删除，不占用当前对话的Thread锁。删除先确认事实文件删除成功，再清理标题，清理失败单独回报，不能将已经删除的会话当作仍存在。锁文件保留供后续进程协调，不作为会话条目。

`TerminalHost`由托管组合入口持有，覆盖空白页和Agent页的整个交互循环；会话切换释放Agent/store，不重复创建终端，真正退出时统一恢复终端状态。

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

`main` 拥有 composition root 和 CLI 参数、命令投影，`tui` 拥有终端交互，`conversation_catalog` 拥有托管会话目录服务。它们不复制 Agent 的循环、工具执行或历史恢复规则。托管应用在外层循环持有唯一`tui::TerminalHost`，空白页和Agent页借用同一终端及差分缓冲；首条提交、模型/会话切换不退出备用屏幕。Agent/store仍按会话操作释放，不与终端寿命绑定。正常退出和错误返回统一恢复终端，Drop为未正常收尾提供兜底。

实际终端绘制统一经过 tui.rs::draw_terminal 与 tui/cursor_backend.rs：绘制前隐藏光标，绘制作用域内暂存显示请求，后端定位成功才显示；错误或退出清理取消暂存。此适配修正依赖的显示/定位顺序，输入框和弹窗仍通过 Frame 声明编辑位置，不让业务状态行自行管理宿主光标。

客户端输入交付由 TUI 协调：按输入意图、启动承诺和真实执行状态选择 start、Steer 或 Queue；`TurnInputHandle` 仍只负责严格准入。输入副本和显示身份用于关联记录回执，初始消息可在对话区提前显示为未确认，只有 Agent 的记录回执才能确认交付。启动期后续输入排队，不能用句柄暂时无活动 Turn 推断应再启动一轮。取消收尾先消费最终回执，`PendingInputs` 将剩余多个普通 Steer 合成一个带新身份及本地来源身份关联的提交，单条保留身份；`steering` 负责旧执行结束后串行启动该提交。来源关联随待确认副本完成或恢复而清理，不扩充核心输入或持久格式，Queue 仍独立。此协调不建立第二份 History，也不让界面接管运行时调度。

`tui/conversation.rs`拥有仅供显示的消息身份、角色/内容类型、原文、内容版本、交付状态，以及唯一的逻辑 ActivityGroup 存储；对话活动条目只引用组的显示段，用户补充和已提交回答形成分段边界。同组各段共享折叠和终态，组变更使相关段的布局缓存失效。节点持有稳定身份和段归属，删除重试预览不移动其他节点的身份，迟到工具结果仍更新原节点。Conversation中的tools是按Session/Call定位的唯一详情存储，活动节点和诊断侧栏均读取它。`tui/activity.rs`拥有组/节点显示状态、固定描述、独立折叠、终态收拢规则及RunActivity阶段映射；TuiState持有唯一当前运行状态并供活动渲染与F3共用。这些对象不是领域History或持久Thread。`tui/markdown.rs`使用pulldown-cmark从原文快照生成带样式和原文位置的终端行；它不接收Provider/SSE事件，不访问文件或改变执行事实。`tui.rs`拥有视口、按条目版本与宽度缓存的布局、条目/节点/字段/原文偏移阅读锚点，以及当前回答位置的显示投影。键盘和鼠标以同一节点身份改变显示状态。ThreadDisplayEntry与RestoredConversationEntry保留持久Turn开始/完成边界，恢复组不依赖猜测消息相邻关系；JSONL格式不变。ToolInvocation表示已接受调用详情，调度前发布一次，实际开始仍由ToolStarted判定。显示层预览只在内存更新，最终内容仍来自Agent返回的已接受回答。Model::sample_observed 默认兼容完整返回，Custom Chat/Responses、SIWC与固定SDK接入显式提供正文快照；固定接入的完整返回也委托同一流实现。Agent 为每个实际采样尝试绑定 ContentScope，tui/content_channel.rs 分离有序生命周期通道与有界最新快照邮箱，terminal 冲刷最后候选后关闭作用域；TuiState 再校验轮次与尝试，避免迟到更新复活。公共 responses_protocol::Session 从自身有序 partial items 派生 ContentPreview；ContentPublisher 去重并在工具出现后永久撤回本响应候选，不建立第二套解析、重试、取消或提交控制器。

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

核心 Trace 的密度按控制面状态转换约束，而不是按底层活动量增长：Model 请求/结果、Call、工具执行和 History 写入形成事件；token、SSE chunk、文件行与扫描项不形成核心事件。M4.0 的工具详情是本地、显式展开的运行投影，不扩大核心 Trace；高频遥测以后由独立 metrics 或采样诊断承担，避免改变审计轨迹的语义与容量模型。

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
- 产品化 TUI、Desktop、IDE 或 Server；M4.0 的受限本地观测交互面不扩展为通用客户端平台；
- 跨 Turn/Agent 调度和 Subagent；当前工具并行限制在单个模型批次。
- 系统化摘要质量判断和更复杂的上下文选择策略。

只有出现第二个真实实现或当前实现造成明确耦合时，才为这些变化增加更复杂的抽象。
