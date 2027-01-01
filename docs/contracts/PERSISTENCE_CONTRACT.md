# Persistence and Recovery Contract

本文规定 Thread 持久事实、新 Session 恢复、checkpoint 与自动压缩的可观察语义；核心生命周期见[行为契约总入口](BEHAVIOR_CONTRACT.md)。

## Persistence and recovery

### 任务类型

`turn_started`携带任务分类；缺失`task_kind`的旧记录解释为Regular，Regular可省略字段，Compact显式保存为`compact`，未知或无效类型不解释为Regular；作为损坏/不支持的历史记录告警跳过，后续完整记录仍可读。实时观察与恢复展示保留同一分类，不能根据checkpoint推断任务类型，因为普通Turn中的自动压缩也产生checkpoint。本兼容承诺是新版本读取旧记录，不保证旧二进制理解新任务日志。

Compact沿用Turn成功、失败、取消及中断恢复事实，不另建可恢复执行对象。checkpoint仍是独立持久事实：未提交候选不进入恢复上下文，已提交checkpoint不因随后取消或终态缺失回滚。恢复保留摘要并按既有规则标记未完成任务中断，不重发旧压缩请求或工具操作。完成压缩不产生普通助手回答，也不占用首次普通对话的自动标题资格。

### Thread权限模式

权限模式由独立`ThreadPermissionStore`保存在按Thread身份关联的`.permissions.json`旁路元数据中，与普通用户消息、模型History及具体动作审批记录分开，不新增JSONL事件或并发写Agent日志。新建根Thread时保存宿主选定的初始模式；已有根Thread通过`/permissions`修改后保存该Thread的选择。broker在策略锁内先原子保存成功，再更新mode／version、使旧请求和缓存失效并发布成功提示；保存失败拒绝本次切换，保持原mode／version，不伪造已切档或JSONL失败事实。重新打开或重启恢复根Thread时使用自身保存的模式，不读取全局默认覆盖，也不从工具receipt猜测。

全局`permissions.mode`是新建Thread的最低优先级初值；空白页显式选择和独立进程临时默认的优先级见[权限来源与范围](PERMISSION_EXECUTION_CONTRACT.md#权限来源与范围)。已有Thread主动选档先保存成功，再更新模式和进程临时默认；保存失败二者不变。空白页主动选择可更新进程临时默认，尚未开始时不创建持久记录。临时默认自身不单独持久化或写全局配置；由它选出的新Thread模式仍按上文保存，进程退出即清空临时默认；恢复／切换Thread及模型重建不更新它。父子会话组共享父broker，其持久owner仍是根Thread，不得被子方装配改成子路径；子方继续／恢复继承父方当时的模式，不恢复旧子副本来覆盖当前父策略。恢复模式不恢复旧Session、待审批请求、批准缓存、活动命令句柄或可重放授权；资源基线和新Session仍由宿主重新装配。父子策略与切档的执行边界见[权限契约](PERMISSION_EXECUTION_CONTRACT.md)。

JSONL的schema不因本次改变，日志读取与只读历史展示继续使用原解析。本次不兼容缺少权限旁路元数据的旧根Thread执行恢复，不提供自动迁移或静默默认补齐；元数据缺失、无效或无法可靠还原模式时明确拒绝建立可执行根Session，不能用全局配置、历史描述或默认ask猜测。不自动删除旧文件，也不为旧对话补建权限元数据。下文关于schema／事件兼容的规则只覆盖日志自身，不能绕过根Thread权限元数据的执行恢复前置条件。

### Thread 工作模型

根 Thread 模型选择使用独立、有界、原子更新的线程元数据，不改写 JSONL 中真实采样或历史。有效模型切换确认后立即持久化，尚未用所选模型发消息也可恢复；编辑旧消息不会撤销后来选择。只读展示和执行恢复读取同一事实。分叉不继承父 Thread 的选择记录；子 Agent 仍按其独立接入规则管理。旧日志可读；不存在选择时只允许可验证的历史身份作为旧会话迁移，不将损坏元数据视为缺省。

### 子方来源与格式兼容

普通Thread保持JSONL schema 1；带祖先背景的子Thread使用schema 2，在创建记录保存父身份、子名称与过滤背景。背景不是子方已执行的Turn，不伪造用户提交或压缩事件；checkpoint替换模型历史时保留来源元数据。旧二进制须拒绝schema 2，不能忽略背景后继续执行。schema编号有效不等于根Thread可恢复，还须满足上方权限元数据前置条件；关系记录可恢复也不等于协作运行体已恢复。

接收方提交协作消息时使用明确的CollaborationMessage事实，保留发送Thread/Session/Turn、消息类型和身份；不冒充真人UserMessageSubmitted。邮箱接收不等于持久记录，尚未消费邮箱没有跨重启承诺。新读取器对未知事件告警跳过，保留原始字节；未知元数据不产生已执行、已授权或来源证据。

自动压缩遇到已记录但尚未采样的协作输入时，原文和来源必须保留在摘要之外，并一并参与容量及有效缩减检查。专用CollaborationCompactionCheckpoint保存摘要及保留尾部；恢复投影与运行态替换一致，不追加第二条消息事实。普通checkpoint与手动compact保持原规则，不补造模型已读证据。

M4使用独立版本化`<子Thread ID>.lifecycle.json`保存模型身份与永久关闭意图；它属于协作元数据，不是对话事实，不与Agent争写JSONL。关系发现只读，不补写恢复事实。仅显式继续取得Thread独占锁后，沿用已有Interrupted与CallOutcomeUnknown修复规则，修复幂等且不重放旧执行。缺失或损坏的生命周期信息不能视为可继续执行；旧子日志仍可只读解析，但缺少关闭证据时拒绝继续。永久关闭先持久化，退出卸载不写关闭；精确语义见[Subagent规则](../../capabilities/subagents.md#行为规则)。

### 受管根会话归档与恢复

归档属于会话目录的可恢复状态，不是 Thread 事件、模型 History、配置或项目登记。只对本账号的受管根会话按完整 ID 与原始仓库身份操作，归档/恢复不改 JSONL、原 ID、标题、仓库或权限，不切断其他客户端或结束 Turn。没有归档元数据的旧资料仍为活动状态，未知附加字段/版本不阻断已知归档状态；损坏或无法解释的归档状态不得被当作允许续接。只读检查原事实不获取写权。

归档、恢复与写入使用同一个 per-thread 写者锁；若已有持有者（即使其当前没有发起 Turn），返回已在使用，不强制释放。归档生效后新版本的普通 CLI/TUI 与显式 stdio 不能以旧 ID 偷偷继续；取得写者锁后、任何日志修复/改写前再次按权威归档事实检查。恢复才允许原 ID 走原有权限与历史规则续接。归档元数据独立于标题或日志，旧客户端可能忽略新状态，仍与更新后客户端遵守现有唯一写者锁。

默认活动目录不展示已归档条目；归档列表可发现原 ID，恢复后重新加入活动目录。桌面移除项目只影响 Desktop 注册/显示和其本地再发现过滤，不定义 Rust 项目注册或仓库生命周期，也不以删除会话替代。

### 只读展示快照

核心事实和实报用量只在完整记录写入、flush及sync成功后发布可读字节水位；非关键 CommandActivity 展示记录可仅 flush，不能把它作为工具成功或输入提交证据；显示读取使用该写方的只读句柄，仅解析已发布前缀，不能从物理文件中一条完整JSON行推断其已提交。部分写入、flush或sync失败不得推进水位。句柄不拥有写入器、不取得写锁，不影响Agent、邮箱或工具执行。

没有驻留写方时，离线显示读取只接纳完整行，忽略并明确标记未闭合末行；损坏行或未知扩展可跳过并给出兼容提示，原始字节保留。显示只投影真实记录，不将恢复校验计算出的虚拟`Interrupted`或`CallOutcomeUnknown`当作已持久事实，不截断、修复或创建日志及锁文件。`active_turn`只表示日志中有未收口作用域，不证明执行器仍在运行；实际恢复仍由取得写权后的`open`负责。

关系目录的轻量读取校验受管路径、首条身份记录、父关系、仓库及生命周期元数据，不反复解析全部正文。选中读取后再核对快照身份及来源；读取期间从离线转为驻留或写方更换，不能发布旧离线结果或旧句柄的冻结水位，须改用当前写方重新读取；连续变化可以明确返回暂未就绪，留待后续刷新，不无限重试。查看行为不恢复旧Session、模型连接、活动句柄或未消费邮箱。

### 宿主状态与checkpoint

WorldState事件在当前活动Turn范围内保存一次已接纳更新，更新包含完整snapshot与changed分区。写入和恢复均校验更新合法性及其与前一基线的一致性，不允许未声明变化的分区偷偷推进快照。持久成功后才应用运行态History；这些宿主事实在成功、失败、取消及中断Turn中均保留，不属于旧未提交助手消息，也不形成用户/助手展示消息。

缩窗的轮前 checkpoint 以 `pre_sampling_downshift` 标识，按实际活跃普通轮的持久输入记录复原本轮原文、已有图片引用（若有）和已载入的 Skill 上下文，按既有协作身份复原待采样消息。使用同一缩窗检查点，不再另加图片检查点、重复人类输入或伪造采样；上一模型的摘要不携带历史或本轮图片字节，冷重开也不自动重发。候选需先通过目标模型的完整输入容量校验；落盘失败不安装候选、当前 Session 停写。旧二进制不理解新增 checkpoint 或阶段用量，不提供兼容层；当前版本继续读旧历史，不迁移或靠显示名猜模型。

WorldStateCompactionCheckpoint在一条记录内保存摘要、Skills清单、待采样协作输入及完整宿主快照；恢复以full_update重建新上下文的宿主状态，包含skill_catalog分区。自动压缩的compactor可读取prepared候选，但最终Skills清单刷新/核对后才单次捕获current_world_state；replacement容量、checkpoint和运行态安装共同使用该快照。显式管理式compact及重复checkpoint保留最近已接纳状态，不读取现场来源。写入失败不安装replacement，停止当前轮；下一次显式输入可在原独占锁下重读恢复，不能重放旧工具。目录同步与旧使用事实的边界见[Skills规则](../../capabilities/skills-local-packages.md#两份清单与实际可见性)。

日志读取继续支持schema 1／2及已有checkpoint；缺少宿主上下文基线时，下一真实请求建立完整状态，不从旧描述推导当前权限。此日志兼容不包括为缺少权限旁路元数据的旧根Thread自动补齐或迁移。未知扩展事件在展示/恢复时告警跳过，不能由未知内容推导当前权限或执行成功。类型化项目规则版本只存身份，不持久化源正文或渲染后的规则项；冷恢复受读取授权与范围验证影响。同步与身份规则唯一见[World State规则](../../capabilities/world-state.md#行为规则)。

### 用户图片引用

含图用户事件仍是一次输入提交，保存 `input_id`、原文字、已有技能选择和有界图片引用（SHA-256、MIME、尺寸、长度），不把 data URL 或文件来源路径写进日志。Thread 私有图片以先写并同步字节、后提交引用的顺序处理；普通历史只投影 metadata；桌面可见缩略及显式大图都按项目、Thread 和已提交引用读取并复验。小缩略是在读时生成的有界派生图，不另写 blob 或历史，也不参与模型输入。丢失或损坏字节只使图片不可见。失败/不确定同步不删除可能被引用的字节；原有归档保留，永久删除沿 Thread 清理，不删用户源文件。

自动压缩可在 checkpoint 保存本轮必须保留的原输入与同一已提交引用，不重复保存图片字节或伪装为另一次用户消息。冷重开保留可视历史，不重发旧图片；实际模型可见范围见[模型协议](../../capabilities/model-protocols.md#用户图片请求)。

### 过程回复的持久来源

过程回复沿完整助手消息或工具批次的 `AssistantState` 保存，不新增重复的 History 消息或独立过程日志。Responses Off 的明确 commentary 保存为 `process_messages`，旧日志缺失该字段时默认为空；Native 从原生 message/phase 投影，Chat 从工具批次的助手正文投影。内部 reasoning 不进入此展示投影。

实时提交回执与恢复投影使用相同的 Step 内消息身份，并由 Session/Turn 限定归属。只有对应事实成功提交后才作为正式内容交付；生成期间预览及未确认 Audit 不写入持久历史。已提交工具批次和独立助手消息中的过程正文在后续取消、失败或中断后仍可恢复，旧未提交助手消息仍遵守原交付规则。不为展示重复写入模型上下文。

### 成功执行耗时

成功 Turn 的终态可携带单调时钟测得的执行耗时，沿终态事实保存并投影给界面。耗时是元数据，不是模型回复、用户消息或工具事实。旧日志缺失该可选值时保持无耗时，不借文件时间补造；无成功提交终态时不得显示为已完成耗时。恢复与实时均只关联本 Turn 最后一条最终回答。

### M0.5 逐消息提交与兼容

显式可 Steer 执行新增 `UserMessageSubmitted { input_id, content }` 和 `AssistantMessageCommitted { content, assistant_state }`。前者是带提交身份的已记录用户输入，空身份拒绝；后者是完整助手消息的独立提交事实，不表示 Turn 已结束。正文与附属状态在同一事件接受，记录成功后才能更新运行态 History 并发布对应消息回执。

新已提交助手消息在后续 Turn 失败、取消或崩溃中断时仍可回放并显示为已交付；极晚用户输入已记录而未采样时保留用户事实，不伪造完成回答。`TurnCompleted` 仍是整个 Turn 成功终态。

`UserMessage`／`AssistantMessage`继续按各自提交语义解释，不补造提交身份或将未提交回答提升为committed消息。下面关于未提交AssistantMessage的规则不适用于明确的`AssistantMessageCommitted`；Failed／Cancelled分支的既有恢复投影不借本次改变。事件兼容不提供缺少权限元数据的旧根Thread迁移，也不承诺旧二进制识别新事件。客户端展示回执去重不等同跨进程exactly-once执行。

以下内容是已经接受的稳定行为语义。当前实现证据和验证入口由 [Capability Index](../../capabilities/README.md) 路由，不能用能力文档反向改写本契约：

- 持久 Thread 日志是恢复的事实来源；Session 中的 History 是从持久事实重建的模型可见运行态，ModelRequest 仍是每个 Step 的请求投影。三者不得合并为同一个所有者。
- 支持的Chat推理及显式接受的Responses回放状态属于对应助手回复的附属事实，与最终正文或完整FunctionCallBatch在同一持久事件中接受；不作为独立工具或Trace正文。缺失与空字符串保持区别，不为旧回复补造推理内容。批次状态与调用整体校验、持久化成功后才能执行工具；提交失败不只保留其中一半。
- Responses附属状态与Chat文字状态独立，保存受限、已校验的原生有序输出项与连接/端点/模型回放作用域；调用快照必须与同批ProviderCallId、名称、原始参数逐项对应，不能成为另一套工具事实。最终正文只采用有效最终消息，不将commentary当作最终回答。不能通过嵌套附属状态丢掉内层Responses状态后继续执行。
- Responses状态的旧字段缺失默认无状态，原Chat日志格式保持；新字段反序列化也要校验原生项。恢复校验整份日志的状态组合与正文/调用对应，包括未交付的助手消息；未提交TurnCompleted的最终状态不进入有效History。密文不解读、不进入Debug/Trace正文，规范请求字节计量包含状态；密文字节不冒充解密后的token计量。
- 恢复按原事件还原附属状态；未提交最终助手消息的状态也不能进入有效模型History。思考关闭和模型切换不删除或改写已有持久事实。model在每次请求时生成目标表示，可读内容和工具因果保留，无法跨源复用的密文留在日志；兼容所需空字段及wire编号重映射仅属于请求，不伪造来源思考或执行结果。JSONL格式不因模型切换迁移。
- 请求容量与规范字节计量包含实际回传的推理内容。checkpoint仍以摘要替代覆盖范围的模型上下文，不制造被压缩回复的推理状态；checkpoint之后的新事实及附属状态照常恢复。思考内容不作为已验证的仓库证据。
- 冷恢复已有 Thread 使用新的 Session。已有写者在关键持久写失败后，可保持同一独占锁重读、修尾并重建运行态，再开始新一轮；不可重放未确认工具。其他写者仍返回 `ThreadAlreadyActive`。
- `TurnCompleted` 是成功 Turn 的提交标记，`TurnFailed` 是正常失败的终态标记。两者都不存在的旧 Turn 才记为 `Interrupted`；已持久化的未提交 AssistantMessage 留在事实日志和审计视图中，但不进入新的模型 History。
- 已持久化的 UserMessage、完整 FunctionCall 与真实 FunctionCallOutput 继续作为历史事实使用。只有 Call、没有 Output 时，不自动重新执行工具；恢复者持久化幂等的 `CallOutcomeUnknown`，并在模型投影中生成同一 Call 的错误 Output，明确结果未知且不可作为仓库证据。
- Thread 日志使用独立、单调递增的记录序号表达跨 Session 顺序。SessionId、TurnId、StepId 保持生命周期归属；持久 Call 引用必须包含 Session 作用域，不能假设 CallId 或 ProviderCallId 跨 Session 唯一。
- 持久化内容是领域事实和恢复元数据，不是原样复制的 TraceRecord、ModelRequest 或 Provider 请求。恢复使用当前 Session 的 instructions、ToolSpec、Provider 和运行时对象；旧文件句柄、网络请求、异步任务和内存实例一律不恢复。
- 每个持久事件独占一条 JSONL 记录；流式读取兼容 BOM、空行、扩展字段/事件以及序号缺口。损坏尾行仅由写者修剪，中间坏行保留字节并提示跳过；原物理序号不重编号。Thread 身份和仓库绑定仍须验证。已知核心事实非法且无兼容损坏依据时仍拒绝执行恢复；只读显示不因此全部失败。
- Repository Binding 描述随 Thread 持久化。恢复时路径不存在、不可读或规范化后不再指向已绑定目标，必须在模型和工具运行前失败；不得自动搜索、猜测或静默改绑仓库。
- 恢复修复必须幂等：重复恢复不能重复写入 Interrupted、CallOutcomeUnknown 或等价修复记录。新 Session 建立后，只有收到新的用户问题才创建新 Turn；只读查看不创建 Session 或 Turn。
- 恢复入口必须报告本次实际执行的低敏感修复动作，至少区分残缺尾部修剪、CallOutcomeUnknown 记录和 Interrupted 记录。报告不是持久事实源，不回流给 Model；恢复界面在当前运行的 Agent TraceEvent 之前展示这些动作。
- Thread 日志永久保留全量事实。每个 Step 在调用 Provider 前，以完整供应商无关 `ModelRequest`（instructions、History 投影和 ToolSpec）的规范 JSON UTF-8 字节数做容量判断；限制由 composition root 通过 `AgentLimits` 显式提供，不冒充供应商 tokenizer 或精确 token window。超限时 UserMessage 已作为事实持久化，但不得记录 `ModelRequested` 或调用 Model；Agent 记录 `ContextLimitReached`，持久化 `TurnFailed(context_limit)`，并返回带限制值和实际值的稳定失败。
- compaction checkpoint 包含其直接覆盖的最后一个 Thread 记录序号和一份可独立替代此前模型上下文的完整摘要，摘要不得为空，覆盖序号必须紧邻 checkpoint。显式 checkpoint 在 Turn 外追加；自动 checkpoint 可以在工具 Output 已持久化、下一 Step 尚未采样时追加。恢复仍校验此前全量日志，然后用最近有效 checkpoint 的摘要加其后事实重建 History；若进程在活跃 Turn checkpoint 后崩溃，只修复 checkpoint 后的悬空事实，不重新执行已被 replacement history 覆盖的工具。旧日志不删除，摘要不伪装为 UserMessage 或 AssistantMessage。
- 普通根会话的自动／手动模型压缩使用 `input_compaction_checkpoint` 同次落盘摘要、现有宿主事实及原用户记录引用。只从已提交的有效日志选择，不从摘要、协作正文或显示文本推断用户输入。保留本轮已记录原输入，另保最近至多四项、合计 4 KiB 的旧轮真实原文（过长可保标明首尾的逐字节节选）。旧输入序号和已有 `input_id` 是引用，不是第二份用户记录。冷恢复、历史编辑与正式分叉尊重引用及有效前缀；早期检查点仍照旧读取，不批量回填。仅本轮旧有已批准的图片持有者仍带像素，冷恢复不会重新读取或发送历史图片。
- 近期保留窗从有效模型历史尾部按连续、完整协议单元逆向确定，不按工具名、业务阶段、场景措辞或固定批次数选材。尾段使用供应商无关历史投影的本地加权估算，独立上限 20,000；不是供应商 token 或计费用量。整个恢复请求仍遵守现有模型容量、字节硬限与续跑余量。优先原样保留公开消息及成组 Call/Output；次邻组仅因长结果装不下时，优先截短最长的结果（同长按原顺序），按 UTF-8 边界保首尾并明确标记省略；只有较长结果腾出的空间仍不足，才考虑下一条；省略标记若会增加同口径估算或编码字节则保持原文。完整参数、身份、配对与失败语义不变。若最小合法组也放不下，则整组进入摘要，不跨过去取更早历史。完整原组和可选近期尾段都进入同次无工具摘要输入，使保留尾段不适用时可退为仅摘要而不丢失该段。完整工具日志不改，持久裁剪引用按来源重建，同一会话冷热和正式分叉不复活已省略片段；更旧的读者不得误读为未截短。未采样 Steer、既有原话和图片按原身份处理，不复活旧原生续链、批准、Skill 权威、图片像素，也不重放工具或改触发点。最终替换仍以实际摘要和请求原有限额、缩减检查为准。
- Responses本地摘要优先使用目标支持的新上下文投影；不支持时剥离不透明状态，使用完整可读正文与工具事实生成通用文本摘要，并标记新上下文；工具结果未收口时不得压缩。自动checkpoint记录`model_context="new_context"`，明确摘要建立新的模型上下文，在同一Turn继续，不能宣称保留原思考链。Production Custom/SDK/SIWC及直接Configured接入均可显式支持该路径；无原生状态的普通Chat压缩保持旧checkpoint和usage比较语义，不因能力声明新增new_context标记。切换本身不触发压缩，仍按原容量阈值运行。旧日志保留全部状态和真实Output；恢复仍校验旧事实，再从摘要和其后事实重建。旧checkpoint字段缺失保持旧语义，不能覆盖Responses状态；显式Thread压缩同样使用上述有标识的降级路径，旧原生状态仍保留在持久事实中。
- 自动压缩只在当前 Turn 已完成至少一个 Step、因工具结果或 Steer 需要下一 Step，且下一次完整 ModelRequest 达到配置 token 阈值时运行。Compactor 使用当前 instructions 和按保留窗规则选出的有效历史来源，追加内置压缩 prompt，并以空 ToolSpec 请求独立的真实 Model 实例；只接受最终文本作为 replacement。Agent 验证摘要非空、请求确实缩减且不超过输入 token 容量及字节安全上限；明确 InputRejected 恢复时允许估算不下降但目标容量已满足的候选。保留近期尾部导致失败时无额外采样地退为仅摘要，然后然后先持久化 checkpoint、再替换运行态 History，并在原 Turn 中采样下一 Step。压缩等待期间接受的输入保留在待消费队列，replacement 安装后再记录并纳入请求，不被旧摘要覆盖。生产composition root从当前profile解析window、输出预留及自动压缩阈值，并冻结于运行快照；auto/manual资料同步与明确应用归[模型服务规则](../../capabilities/model-services.md#自动上下文预算与应用)，不在Agent内置固定厂商容量。
- 压缩请求最终失败、没有有效缩减、缩减后仍超过硬上限分别以稳定失败结束当前 Turn；既有 UserMessage、Call 和 Output 保留，不安装无效 checkpoint。每个容量检查点最多接受一次自动压缩结果，不进入无限压缩循环；请求尝试、取消与提交竞争按[压缩请求重试契约](TURN_CONTROL_CONTRACT.md#compaction-request-retry)执行。
- 最小持久事件显式表达 ThreadCreated；Session 本身不作为可恢复对象写入持久日志，也不需要 SessionStarted/SessionEnded 领域事件。Turn、Call 和恢复事实可以携带产生它们的 SessionId 作为来源与局部 ID 作用域，但这只是事实归属，不代表旧 Session 仍然存在。恢复记录明确引用被中断的旧 Turn。
- UserMessage 必须在请求 Model 前持久化，FunctionCallBatch 必须在执行任何工具前持久化，FunctionCallOutput 必须在下一次模型请求前持久化，AssistantMessage 和 TurnCompleted 必须在向用户宣告成功前依次持久化。进程只能在已持久化事实的基础上推进副作用。
- 写入、flush 或同步中途失败后，不发布该次提交的成功回执、不应用对应运行态 History，当前 Session 停止推进；失效写入器不得继续追加或在销毁时重试尚未写出的缓冲内容。已经写出的字节不回滚：失败可能留下残缺尾部，也可能留下完整但未确认同步成功的记录。重新打开按实际可读且通过校验的日志恢复，不把“调用返回失败”解释为记录一定不存在，也不把进程内可读性等同断电后的耐久性。

### Parallel result durability — practice 0005

并行完成与持久提交是不同边界。并行批次的真实结果先进入 Agent 的单批次结果槽，按核心契约规定的时机和 Call 顺序追加 FunctionCallOutput；不为乱序完成建立第二份持久日志，也不以 Trace 作为恢复输入。每项结果仍受现有输出上限约束，此处不新增 Call 总数门禁。

协作式取消会保留已接受但尚未提交的真实结果，补齐其他调用的取消结果并有序提交。进程崩溃则无法保留只在内存中的结果：日志中有 Call 而没有 Output 的调用按现有 CallOutcomeUnknown 恢复，不重放工具。若有序提交到一半失败，已持久化的前缀继续保留，未持久部分在恢复时判为未知，当前 Session 必须停止。不能将“工具已完成”观察事件解释为结果已经耐久保存。

### Context capacity and continuation

未配置自动 Compactor、首个 Step 已超限或自动压缩未被触发时，下一次完整 ModelRequest 超过硬门禁仍以 `ContextLimitExceeded { limit_bytes, actual_bytes }` 结束 Turn，不调用 Provider。

上下文控制使用显式 token profile：window 减去输出预留得到输入容量，达到自动压缩阈值时压缩，超过输入容量时在 Provider 调用前失败。最近一次成功请求的 Provider input usage 是权威锚点；其后新增 History 使用该 adapter 的完整请求估算差值补齐。没有锚点或 checkpoint 替换使旧基线失效时，对完整当前请求估算，并明确标记为 `estimated`。`ContextLimit` 仍对规范请求 JSON 施加独立的 16 MiB 字节安全门禁，但该门禁不冒充 token window。完整批次仍先原子记录，再按[核心调度契约](BEHAVIOR_CONTRACT.md#tool-scheduling-by-step-capability--practice-0005)执行；未取消时记录各调用真实 Output，取消时按[Turn 控制契约](TURN_CONTROL_CONTRACT.md#turn-cancellation)的已完成、中止未确认或未启动跳过语义收尾。批次使上下文增长超限时，在下一次模型请求前终止，不丢弃或伪造已发生的结果。历史 Thread 中已有的 `model_request_limit`、`tool_call_limit` 失败事实仍可恢复，但新运行不再产生它们。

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
10. 当前模型投影超过配置容量且不能安全轮前压缩时，UserMessage 与失败事实留在 Thread 全量日志中，目标 Provider 不被调用；显式写入 checkpoint 后，新 Session 的模型投影只包含 checkpoint 摘要和其后事实，checkpoint 之前的事实仍可审计。
11. 持久 Thread 已绑定时，Call batch 与 Output 必须先成功持久化再进入进程内 History；普通执行记录由唯一 Agent writer 将 store 暂移交单个阻塞任务、等待耐久结果再接回；Call batch/Output 先按已有身份索引做增量校验，耐久提交后直接 append，不复制无关历史。取消不撤销已开始的耐久提交；不设写盘超时。任一 Thread 写入或同步失败后，当前 Session 不得继续接受新 Turn，必须通过重新打开 Thread 执行恢复。

## 请求用量持久化

每次普通模型请求取得实际供应方用量后，在原Thread JSONL追加一条`ModelUsageRecorded`。记录保存供应方输入、缓存读取、缓存写入、输出tokens及实际服务/模型身份，沿ThreadRecord的Session/Turn/Step标识归属。缺失缓存字段与明确零值分别保存，不从消息正文或诊断日志猜计数。没有绑定ThreadStore的库内存运行仍只发布实时观察。

计量先成功写入、flush并同步，随后才发布`ModelUsageMeasured`。写入失败沿既有持久化失败规则停止当前Session，不发布成功计量；完整写出但同步失败的记录，重新打开后仍按实际通过校验的日志恢复。响应规范化失败、输出上限等非自然终态以及随后助手消息/工具批次提交失败，不撤销已报告用量。失败的重试尝试和最终请求的用量逐次独立记账，不重复计算同一回执；独立手动压缩与同模型自动压缩保持原计量。缩窗轮前的单次旧模型摘要若返回可核验用量，按旧服务和模型写入 `DownshiftUsageRecorded`，作用域为同一 Session/Turn、无 Step；即使随后候选不合格，也不撤销已发生的用量。未返回用量或取消时未取得结果，不估算、不补发。

同一Thread内普通用量的`(session_id, turn_id, step_id, attempt)`与轮前用量的`(session_id, turn_id)`分别唯一，写入及恢复均拒绝重复或不完整身份；跨Session复用Turn/Step合法。`ModelUsageRecorded.attempt` 为可选正整数尝试号，缺失按1处理（原有单样本记录无需迁移），与显式1为同一身份；实际第一次尝试仍省略字段，后续记录真实尝试号，不因某次请求未报用量而重排。不保证旧二进制能重开含同Step多尝试计量的新日志。计量不参与模型History重建、消息正文或工具因果，不改变请求、缓存key、前缀及上下文估算。checkpoint只替代模型上下文，不裁剪Thread累计。主线程和子Agent各自保存在自己的Thread中，不自动合并。

ThreadStore从完整事件流通过共享`UsageSnapshot`规则计算累计及最近样本；`RestoredSessionView.usage`传给界面一次性初始化，实时样本继续使用同一规则累计，不将旧记录重放为Trace。无需独立统计sidecar或统计checkpoint缓存。

普通样本可选 `context` 仅保存客户端四类估算、前缀摘要与变化类别，不含正文或凭据；缺失字段兼容旧记录，不完整可选诊断降为未知，不改变有效用量的恢复。`UsageSnapshot.recent` 只保留最近32个普通样本，缩窗用量沿原累计/最近请求口径但不进入趋势；完整持久事实不截断。估算为最近已计量请求的观测快照，不改变实际请求、计量、压缩或准入。

新建Thread头包含`usage_tracking: true`，没有该标记的已有对话保留历史统计不完整状态，并从新计量记录开始累计；不补造旧计数、不改写旧头或消息。此标记只说明本版本开始持续保存提供了用量的样本，不声称供应方总会报告所有分项。不提供旧二进制读取新计量事件的兼容或回滚适配。


## 正式会话分叉

分叉由用户选择，在同一项目中登记一个独立的普通根会话。默认在空闲来源的最近一个有持久终态的普通对话轮末尾分叉；历史方式携带真实普通轮的提交锚点，包含所选轮，允许同一客户端持有的来源继续运行。终态包括成功、失败或用户取消，不包括独立压缩、没有终态的普通轮和恢复合成的中断。没有可用轮、锚点无效或不确定能否读到持久边界时，不拿其它位置替代。归档和子代理记录不提供这个入口。

普通分叉保持来源会话及文件原状，两个会话仍使用同一个项目目录和现存文件；普通分叉本身不回滚文件或网络副作用。显式 Turn Rewind 的工作区恢复与轮前分叉规则见下节。分支带持久聊天记录、已提交的公开过程回复、历史工具事实、可用的历史附件，以及截至锚点的有效压缩结果。若有附件原已不可读，仍按已有的缺失附件方式显示；新分支不读取用户当初的原文件路径。后续采样使用新根的正常配置和上下文准备：不延续来源的私有推理/供应商回放、授权/审批、协作或工具执行，历史文字不授予权限。分叉本身不发模型请求。

Rust 用真实目录与来源写者已同步的日志边界；脱机读取必须能锁定此空闲来源，不能修复或写入它。分支的持久日志在相关资料准备成功后最后公开；同一操作 ID 可读回已经登记的分支，不能在来源推进后悄悄改成另一个切点。客户端不以按钮点击、模型回执或时间线页码代替实际分叉结果，不在有不确定结果时自动另建分支。

## Turn Rewind 与轮前精确分叉

用户选择已结束普通轮，在宿主空闲源租约下预览/确认工作区恢复。代码快照与对话日志独立，存于用户本地数据目录；快照保留量不限制对话历史。Git 轮前/轮后快照使用私有影子索引与对象库，非 Git 只记录编辑工具触及文件。具体覆盖、冲突、保护快照及容量见[编辑能力](../../capabilities/coding-edits.md#持久-turn-rewind)。

轮前分叉按来源 Session/Turn 找到真实 TurnStarted 的前缀边界，首轮前允许空历史；不把终态序号、界面行号或当前页当轮前边界。复用普通分叉的附件复制、独立根身份和落盘发布语义，原日志不改。代码+对话模式先验证预览/冲突，再物化分叉，再带预览 token 恢复文件；分叉失败不改代码。后续文件恢复失败时已物化的分叉和保护快照保留供核对，不能宣称两个动作已原子成功。重复同次分叉身份只读取已有回执。

仅代码恢复保留模型历史，并在之后任务准备中提供宿主恢复事实，提醒历史工具结果不再证明当前工作区。恢复本身不发模型请求，不重放工具/命令，不复制旧权限授权；确认覆盖只针对预览内的文件状态。运行中、未完成持久终态或他端持有来源不能通过冷读入口还原。

## 编辑最后一条已提交输入

编辑预览只读取已提交的完整输入、附件引用和可用性，不改历史、不占用模型轮。确认重发时，写者核对仓库、会话、物理记录序号、来源 Session/Turn 和原 input ID，且它仍须是最后一条已提交的人类输入。未送达队列、尚无落盘回执的插话、旧无精确身份的记录不能冒充目标。确认使用新的 input ID 和一次操作 ID，不复用旧回执。

一次原子追加持久确认事实，包含原输入锚、替换输入和新轮归属。原日志及其图片引用、真实工具结果和费用账目完整保留；有效聊天、后续采样、历史选择和来源显示统一使用同一有效投影。首条输入编辑从旧轮前重发；插话编辑保留原轮中的前文与其前方已提交的合法工具事实，不把这段预留前缀伪造为一个成功完成的旧轮。目标之后的旧输入、答复和压缩/World State 不回流。文件、终端、网页及外部副作用均不回滚。

运行中确认需先核对已选输入和所需附件，沿普通取消底层边界停止原运行，不绕过待审批。原轮真实终态及记录回执完毕后再次核对锚点；若另外一条已成功落盘成为最新输入，不替用户编辑它。编辑停止不触发普通取消后的自动补发，但保留未送达副本及队列的身份/次序。新模型仍走既有准备和权限。保留图像按原附件内容复验；新增图像沿用普通附件规定，不换模型，不把少图或纯文字当成提交成功。

“接纳了操作”、“新输入已持久提交”和“新模型成功返回”互不替代。结果未知时按同次操作 ID 对账；不会自动重发。回执已存在即使该模型随后失败，历史仍已切到新输入；未提交也不会出现截掉旧对话却没有替换输入的版本。支持该功能的新版可以读此前的现有日志；已含编辑提交的日志需要支持该格式的版本读取。

## Verification evidence and trust

`verify.json` stores owner-configured check commands. Project verification content is trusted by SHA-256 through local `verify-state.json`; session choices are scoped by workspace and thread. Configuration writes use a closed temporary handle before atomic replacement. Check output is not a model tool parameter: host-only file sinks retain stdout/stderr beside uniquely-created attempt JSON. A new process reusing turn/attempt numbers cannot overwrite old evidence. These files are evidence, not executable authorization or transcript success facts; read failures, cancellation and unavailable review must not become a passing result. The model receives bounded feedback, while local evidence remains readable.
## 受管 Worktree 与会话绑定

显式worktree子方仍在父会话分区的subagents目录保存历史与关系，日志RepositoryBinding改为隔离checkout对应子目录；跨绑定归属须匹配宿主受管标记的source与owner，不凭任意路径认领父子关系。普通共享子方行为不变。只读子历史、列表、恢复均使用同一归属验证。

主会话/正式分叉使用独立目标工作区分区；`fork_conversation_into`只改变新副本绑定，保留精确已提交历史前缀，原日志不改写。来源会话可能位于另一工作区，不能将来源Thread ID误当当前工作区文件位置。

受管checkout/临时分支回收后，标记与私有Git快照引用保留；历史读取允许已核实受管且已回收的逻辑绑定，不为查看而重建目录，也不将缺失目录视为可执行权限。显式续开/续派才恢复checkout，重新使用当前宿主权限。Git快照不改用户HEAD、真实index或stash；原分支不自动commit/push。合入与清理分别报告，失败保留真实成果。工作区细则及残余风险见[Worktree指南](../guides/worktrees.md)。

### 兼容读取与文件边界

工作模型、权限和归档 sidecar 忽略未知字段及较新 schema 标号，已知身份、权限枚举和归档语义仍须有效。文件 open/rename/set_len 遇短暂占用作有限短退避；部分 JSONL 写入不重试整条。正常符号链接和 Windows junction 可用于显式读取/保存，文件身份按规范路径核对；删除/孤儿清理不递归跟随外部目录链接。压缩阶段在同一提交序号下复用读取快照，下次追加即失效；不会为它改变持久历史。旧重复 usage 身份去重并标记统计不完整，实际新用量仍严格耐久提交，绝不当展示遥测丢弃。
