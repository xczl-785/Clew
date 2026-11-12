# Interaction architecture

本文说明 CLI/TUI 与应用组合入口如何投影运行事实、管理输入和终端资源；不拥有模型循环或持久事实。整体依赖见[架构总览](ARCHITECTURE.md)，用户行为见[界面契约](../contracts/INTERFACE_CONTRACT.md)，事件生产规则见[观测契约](../contracts/OBSERVABILITY_CONTRACT.md)。模型管理页面与配置事务的协作另见[模型接入架构](model-access.md)。

## Client inputs and application ownership

### Read-only collaboration routes

`tui/collaboration.rs::CollaborationUi`拥有父方、子方列表及只读详情的前景路由，输入来自`ManagedTuiContext`注入的父方`CollaborationView`。父`TuiState`及执行Future保持原对象；每个子方详情只持显示快照与阅读状态，复用对话、活动、工具详情及纯文本选择组件，不建立可执行Session。`snapshot_view`将`ThreadDisplayEntry`映射为展示输入，不消费协作工具结果JSON，也不将子方来源消息映射为真人输入。

刷新任务单个在途，按父ID、子ID和请求代次接纳结果；展示序号未变化时保留现有布局和阅读状态。真实状态变化与主方新增内容提示消费已知事实，不用相对时间或业务进度猜测。EventReader与运行中select均检查协作前景，Esc只导航；审批仍先于协作视图接收事件，父方草稿、取消句柄和队列归原owner。存储和关系责任见[架构总览](ARCHITECTURE.md#subagent-运行时与应用适配)，入口及按键唯一规则见[界面契约](../contracts/INTERFACE_CONTRACT.md#read-only-collaboration-navigation)。

### Application input resources

人工审批资源摘要只消费 `Action::permission_scope`，由ToolRegistry在实际ResourceDecision计算处附加 `PermissionRequestScope`；独立 `command_policy_reason` 来自同一次宿主CommandRisk分析。原始参数与理由保持原样，显示层不重复计算资源准入、不从脚本或英文原因字符串猜权限。这些临时呈现字段不进入持久schema或替代批准/最终启动门禁；显式require_escalated但仍需保留deny时，摘要仍以实际计算出的沙箱/额外资源为准。

权限显示由 `tui/permission_approval.rs` 拥有选档和人工请求的局部页面状态，不拥有执行权。`PermissionApprovalPanel` 只消费 `ApprovalBroker::pending` 中的Ask请求；Auto转人工沿同一入口。`TuiState::sync_tool_reviews` 将完整待审事实按当前Thread/Session/Turn/Call投影到活动组的 `ToolNode.reviewing`，只有Queued节点可显示审查中；实际开始、结果或组终态清除此临时显示。它不新增Trace、History或持久schema，也不为子方调用制造根对话节点。工具结果的细分标签消费独立审批receipt，不从错误正文猜测来源。EventReader的人工请求保护和普通Esc路由对应这一前台边界，资源授权和最终启动门禁仍留在broker/执行域。

文件路径补全按[文件引用契约](../contracts/FILE_REFERENCES_CONTRACT.md)划分责任：`file_search::FileSearchSource`由绑定仓库和有效权限构造，拥有通过`RepositoryAccess`执行的有界路径扫描及根内`.gitignore`过滤；`FileIndex`持有有界路径缓存并提供纯内存模糊匹配。应用组合根注入当前工作区的source和共享执行域；`tui/file_search_interaction.rs::FileSearchUi`拥有扫描与后台CPU匹配、结果接纳、取消和专属任务收尾，`tui/file_popup.rs`拥有当前查询片段、候选、选择与绘制。扫描只在Turn空闲且执行域当前无任务时通过`run_host_job` Shared启动，不直接从按键入口遍历文件系统，也不占用模型Call身份。

Turn运行或Exclusive期间复用缓存或延后读盘，原命令观察／停止链路保持可达。新Turn、模型／会话切换和离开视图前，取消当前搜索并等待本UI专属owner的宿主任务真实退出，不等共享域中其他任务。目录／规则读取保留权限复验；纯CPU匹配不访问文件系统。切换工作区或权限视图不复用旧source／缓存，旧查询结果不能安装到新输入。

`FilePopup`拥有本次打开的忽略项模式，F9切换时立即清空可确认候选，关闭复位；`FileSearchUi`将模式绑定到索引，切换释放旧匹配接收端、取消旧扫描并拒绝其迟到结果，下一次扫描仍由空闲和共享执行域门禁决定。包含模式只改变`FileSearchSource`的ignore读取／过滤，不改变RepositoryAccess权限、链接及容量边界，不成为全局偏好或持久输入元数据。

托管会话与旧文件级resume入口均通过`SessionFactory::file_search_source`装配，并共享factory的`ToolExecutionRuntime`，避免恢复入口产生不可见的第二个执行域。

选择仅修改`InputEditor`的普通路径文字，Skill身份和粘贴块仍由原所有者维护。TUI结果不成为另一份History或文件快照；Queue／Steer、容量及恢复继续消费既有文字提交链。资源限制、迟到结果与用户反馈归搜索生命周期，不转移到模型适配器或Thread store。

`InputEditor` 拥有折叠粘贴块：显示UTF-8范围、标签和独立正文，复用已有技能引用的原子范围编辑。`text`/光标/选区仍使用显示坐标；`expanded_text`和`expanded_range`在提交、复制边界还原正文。渲染只投影标签和高亮，selection负责单击与拖选的区分，TuiState负责Alt+Enter及交付。展开将正文替换回普通文本并移除块元数据；clone/草稿恢复保留未展开的块。不改变终端传输或Agent消息类型。

Windows 明确粘贴传输由固定版本 crossterm 补丁负责：协议启停与 VT 模式成对恢复，ANSI 解析在依赖内部，不进入编辑器或 Agent。初始化只对 Unsupported 保留兼容回退；其他启用失败清理后终止，退出仍尝试所有清理并报告粘贴模式恢复错误。实际 Ctrl+V 键由 selection/clipboard 的现有请求所有者处理，显式 Paste 与异步剪贴板结果共用编辑入口。依赖来源、升级退出条件及实机证据见[交付记录](../archive/2026-10-29-paste-burst.md)。

`tui/paste_burst.rs` 复用固定版本 Codex 的纯输入识别状态机，仅判断时间窗口、字符缓冲和释放，不认识 Agent、权限或消息提交。`TuiState` 拥有当前编辑上下文的识别状态，在快捷键分发前处理、事件循环 tick 时释放；`InputEditor` 负责字素边界和引用安全的文本操作。显式 Paste 与识别出的粘贴共用编辑入口，视图/光标切换前释放旧缓冲，避免跨编辑目标误投。来源与许可见根目录第三方声明。

`tui/steering.rs::InputDelivery` 收拢输入交付身份、当前 Turn 回执去重、待启动顺序和队列准入；其 `begin_turn`、`accepts_receipt`、`next_start` 管理局部转换，外层仍决定运行状态与模态界面是否允许启动。`tui/pending_inputs.rs` 拥有客户端输入身份、待确认/拒绝副本、有限重试预算与普通 Queue；这些副本不等于持久对话。`tui/steering.rs` 将准入拒绝映射为保留或后续提交，并按记录回执更新展示；助手提交与预览槽分离。`tui.rs::run_loop` 继续拥有唯一 Agent future，仅在旧 future 返回并处理已到回执后串行启动下一项，运行中通过独立输入句柄提交。客户端不直接改 History，也不复制模型循环。正常托管入口已接入该协调；当前活动工作仍以 STATUS 为准。

`tui/session_picker.rs::SessionPopup` 拥有会话列表的过滤、候选、查询/改名草稿、删除确认、鼠标命中和弹窗绘制；通过 `SessionAction` 把关闭意图或应用操作交回 TuiState，不保存或删除文件。`tui/rendering.rs` 负责终端布局、显示行缓存和绘制；它消费现有状态和投影，不执行输入提交或决定 Turn 生命周期。TuiState 保持跨领域协调与前台事件路由，不将这些显示状态复制到另一个事实源。

界面反馈按操作所有者组织：会话弹窗持有会话操作失败与确认提示，模型/配置管理页面投影配置问题，输入模块判断发送与命令错误，并将完整结果发布到公共消息区；应用组合根跨界面重建传递的结果也按这些归属处理。运行事实仍只有 RunActivity 投影，不借通用 status 字符串或文案前缀控制显隐、颜色。左下角通用状态文本保持移除，成功操作可以由实际界面状态表达；需要操作回执时使用公共本地通知入口，不以日志作为界面反馈的来源。

公共本地通知由当前 TUI 视图拥有，业务调用方只提供内容与语义级别。普通通知在输出安全边界排队显示，需要立即处理的本地错误直接显示；展示适配将通知转为 Conversation 的显示条目，渲染层负责紧凑样式、布局和重绘。该队列不跨视图、不进入 Agent／Thread store，也不是全局事件总线。实际设置由原配置所有者保存；普通回执不持久化，重新恢复 Thread 不恢复回执。持续操作的身份更新与终态、以及 Agent 驱动的持续状态载体统一纳入[公共消息生命周期](shared-message-lifecycle.md)。输入校验仍由原所有者决定，实际失败经 `report_input_feedback` 即时追加公共本地消息；draw与轮询不重复发布。模态局部反馈留在对应页面。Thread恢复事实仍由持久投影提供，本次恢复修复动作另以公共本地提示显示。

`ConversationCatalog`拥有会话列表的手动与生成标题，单独保存在应用数据目录的`<thread-id>.title.json`中，不写入Thread事件或Provider消息。TUI只管理编辑草稿与候选路径；保存成功后重新投影列表，沿用原JSONL修改时间排序。标题写入采用同目录临时文件、sync和原子替换；独立的元数据锁串行化改名与删除，不占用当前对话的Thread锁。删除先确认事实文件删除成功，再清理标题，清理失败单独回报，不能将已经删除的会话当作仍存在。锁文件保留供后续进程协调，不作为会话条目。标题sidecar兼容旧字符串，新格式保存可选标题及生成请求身份；空手动标题作为覆盖决定保留，生成尝试先占位再调用模型。完成时在同一元数据锁下复验请求身份和事实文件，避免手动编辑、删除与迟到结果竞争。

`TerminalHost`由托管组合入口持有，覆盖空白页和Agent页的整个交互循环；会话切换释放Agent/store，不重复创建终端，真正退出时统一恢复终端状态。它同时拥有`conversation_title::TitleTasks`的应用级后台任务，跨会话存活，退出时中止等待。`main`注入冻结模型配置，TUI只依据成功终态提交一次元数据生成意图；`conversation_title`直接消费Model契约做有界无工具请求，不创建Agent、研究History或Thread。结果经ConversationCatalog提交，TUI轮询完成并刷新可见列表；偏好对象不承担任务生命周期。

## Terminal, delivery and conversation projection

主布局由`rendering::MainLayout`返回具名区域，拥有屏幕预算与兄弟区域间隔。输入期望高度由`input_requested_height`测量，最终`InputGeometry`拥有正文、提示符、底行提示和光标几何；两阶段共用`input_content_width`。键盘从最近绘制的输入外框经同一宽度规则取得编辑列数，不缓存第二份宽度；输入外框仍用于点击聚焦。`TuiRegions::conversation_content`唯一派生对话内容矩形，供换行缓存、视口、绘制、动画可见范围及内容行命中使用；外框继续拥有滚动条命中区域。输入编辑器、阅读锚点和事件顺序的所有权不变。

`main` 拥有 composition root 和 CLI 参数、命令投影，`tui` 拥有终端交互，`conversation_catalog` 拥有托管会话目录服务。它们不复制 Agent 的循环、工具执行或历史恢复规则。托管应用在外层循环持有唯一`tui::TerminalHost`，空白页和Agent页借用同一终端及差分缓冲；首条提交、模型/会话切换不退出备用屏幕。Agent/store仍按会话操作释放，不与终端寿命绑定。正常退出和错误返回统一恢复终端，Drop为未正常收尾提供兜底。

实际终端绘制统一经过 tui.rs::draw_terminal 和 tui/rendering.rs 与 tui/cursor_backend.rs：同步输出事务包住差异绘制和最终光标定位；非空差异先隐藏光标，再写字符，最终定位成功后显示，保护不能完整遮蔽中间写入的终端。空差异且位置未变时不发送Hide/Show/Move；仅编辑位置变化时只定位。后端缓存实际可见性和位置，未知原始写入、清屏、追加行及I/O失败使对应缓存失效，已知同步帧命令不使位置失效。错误或退出清理结束事务并取消暂存。输入框和弹窗仍通过Frame声明编辑位置，不让业务状态行自行管理宿主光标。

运行循环按输入、观察批次、可见动画、任务结束及后台实际变化请求重绘，合并到下一次绘制；配置轮询仍每750ms执行，但无变化时不请求重绘。首次进入运行与结束都显式请求一帧，可见动画保留50ms节奏；未建立第二个光标闪烁计时器，普通输入使用终端默认形态。该机制沿用现有循环和Ratatui，未引入Codex源码依赖或自有Terminal分叉。

客户端输入交付由 TUI 协调：按输入意图、启动承诺和真实执行状态选择 start、Steer 或 Queue；`TurnInputHandle` 仍只负责严格准入。输入副本和显示身份用于关联记录回执，初始消息可在对话区提前显示为未确认，只有 Agent 的记录回执才能确认交付。启动期后续输入排队，不能用句柄暂时无活动 Turn 推断应再启动一轮。取消收尾先消费最终回执，`PendingInputs` 将剩余多个普通 Steer 合成一个带新身份及本地来源身份关联的提交，单条保留身份；`steering` 负责旧执行结束后串行启动该提交。来源关联随待确认副本完成或恢复而清理，不扩充核心输入或持久格式，Queue 仍独立。此协调不建立第二份 History，也不让界面接管运行时调度。

`tui/conversation.rs`拥有仅供显示的消息身份、角色/内容类型、原文、内容版本、交付状态，以及唯一的逻辑 ActivityGroup 存储；对话活动条目只引用组的显示段，用户补充和已提交回答形成分段边界。同组各段共享折叠和终态，组变更使相关段的布局缓存失效。节点持有稳定身份和段归属，删除重试预览不移动其他节点的身份，迟到工具结果仍更新原节点。Conversation中的tools是按Session/Call定位的唯一详情存储，活动节点读取它。`tui/activity.rs`拥有组/节点显示状态、固定描述、独立折叠、终态收拢规则及RunActivity阶段映射；TuiState持有唯一当前运行状态并供主对话活动渲染使用。这些对象不是领域History或持久Thread。`tui/markdown.rs`使用pulldown-cmark从原文快照生成带样式和原文位置的终端行；它不接收Provider/SSE事件，不访问文件或改变执行事实。`tui` 拥有视口、按条目版本与宽度缓存的布局、条目/节点/字段/原文偏移阅读锚点，以及当前回答位置的显示投影。主对话鼠标按可见节点身份改变折叠状态，正文始终占用完整body，不保留诊断侧栏导航。ThreadDisplayEntry与RestoredConversationEntry保留持久Turn开始/完成边界，恢复组不依赖猜测消息相邻关系；JSONL格式不变。ToolInvocation表示已接受调用详情，调度前发布一次，实际开始仍由ToolStarted判定。显示层预览只在内存更新，最终内容仍来自Agent返回的已接受回答。Model::sample_observed 默认兼容完整返回，Custom Chat/Responses、SIWC与固定SDK接入显式提供正文快照；固定接入的完整返回也委托同一流实现。Agent 为每个实际采样尝试绑定 ContentScope，tui/content_channel.rs 分离有序生命周期通道与有界最新快照邮箱，terminal 冲刷最后候选后关闭作用域；TuiState 再校验轮次与尝试，避免迟到更新复活。公共 responses_protocol::Session 从自身有序 partial items 派生 ContentPreview；ContentPublisher 去重并在工具出现后永久撤回本响应候选，不建立第二套解析、重试、取消或提交控制器。

## Selection and clipboard ownership

`tui/input_editor.rs` 拥有原始草稿、字素光标、视觉行与编辑选区；主绘制器给出实际输入几何并按同一范围高亮。`ConversationLine::copy` 由正文投影生成可复制语义文本和单元格映射，独立于阅读锚点和视觉装饰。`tui/selection.rs` 的 `SelectionState`、`CopyDocument` 协调选择、工具点击释放、快照重排和只读详情区域；显示快照不成为第二份运行事实，实时 Conversation 继续更新。

`tui/clipboard.rs::ClipboardWorker` 只拥有有界异步读写及结果，不持有草稿/选区。Windows 通过 arboard 读写原生纯文本，后台线程按需启动并复用；读写共用一个在途槽位，退出不等待阻塞 OS 调用。TuiState 以请求身份、选区或输入文本/光标及操作代数接收结果，旧完成不能操作新选择或新草稿；粘贴结果经 `Event::Paste` 复用输入清理，不触发提交。空闲、运行和收尾事件路径均先处理有效选区复制，再判断 Ctrl+C 退出；EventReader 在每个事件被UI处理后接收 `escape_cancels_turn` 判定；存在弹窗或候选时Esc只由前台消费，无前台层时才请求Turn取消。候选状态在确认下一事件前同步，快速连续按键无需等待绘制。当前交互规则见[选择能力](../capabilities/tui-conversation.md#选择与纯文本复制)，取舍和后续验证边界见[复制方案](mouse-selection-copy-plan.md)。

## Process messages and elapsed time

工具状态的标记、颜色和本地化标签统一归`activity::ToolStatus`；摘要和详情只消费该投影，不推断执行结局。`tool_status_span`按生成摘要中的源字节位置定位状态标记，不依赖具体符号字形，也不匹配路径或工具输出中的符号。仅Running标记参与动画；恢复的Unknown不能显示为执行失败。

主对话过程组不设专用键盘焦点或持久选中节点；鼠标按当前可见摘要身份切换折叠并标记manual保护，不抢输入焦点或强制暂停跟尾。工具摘要前缀和续行装饰常量由activity模块集中拥有。普通消息的交付说明与背景padding由渲染器内部私有步骤生成，耗时和正文复用低层`plain_lines`换行，不再用临时消息反调完整消息渲染器。可见块间分隔继承该块末行身份，并使用尾部分隔字段，确保在正文和耗时之后排序且不可当作摘要点击。

普通消息由`rendering::message_lines_localized`统一派生正文列宽后交给纯文本/Markdown换行；`ConversationLine::decoration`独立承载首行标记、续行缩进与用户背景，`conversation_display_line`在正文样式之后应用装饰，`draw_body`补齐用户消息行右侧背景。状态标题仍由DeliveryState投影，原文与body_start不随普通角色标题退役改变。`elapsed::append_footer`保留独立元数据位置并紧接回答；工具标题续行与详情由`activity::indented_rows`管理视觉缩进，装饰不写入节点源字节。

过程回复由模型适配层按正文与 phase 区分，`history::AssistantState` 统一提供有稳定身份的展示投影；Agent 在提交成功后发布 `AssistantProcessMessageCommitted`，Thread 恢复投影生成对应 `AssistantProcessMessage`。TUI 将其作为工作组中的 Markdown 节点，与工具共享组级折叠及阅读锚点，最终回答仍是独立记录。过程消息不另建业务生命周期、不复制 History，也不通过 Trace 携带正文。

过程流式复用 Responses Session 的解析状态和独立 ModelContentObserver，明确 commentary 与最终正文候选分别投影；适配器提供消息身份，Agent 加执行尝试作用域，TUI 更新预览并消费提交回执原位确认。快照可合并，生命周期事实保持有序；工具到达不能撤回已明确的 commentary。单条供应商消息完成不能代替整次响应接受与持久提交，预览/Audit 不是 Thread 事实。Chat 无明确 phase 时保持完整响应后的既有过程投影。

执行耗时由 Agent 的 Turn 生命周期计量，成功终态持有可选时长并经实时/恢复投影交给 TUI；显示层只负责将时长附到本 Turn 最后一条最终回答及中文格式化。它不进入模型正文或 History，也不由终端刷新频率、文件修改时间或单个模型请求的耗时推算。

## 终端标题与输入区状态

`TerminalHost`持有`window_title::WindowTitle`，在会话或模型运行循环之间保留所有权，退出时恢复原标题。标题采用“项目短名 · 会话名”，无会话名时回退CodebaseAgent；只在内容变化时写终端，过滤控制字符并限制宽度，不新增标题生成请求。Windows保存并恢复原控制台标题，其他平台使用终端标题栈，后者取决于终端支持。

`TuiState::title_activity`从现有事实纯投影`window_title::Activity`：真实Ask审批面板优先为NeedsAction，其次`running || pending_inputs.starting()`为Working，其余Idle。不能使用包含权限选择页的`permissions_modal_open`替代真实审批，也不以正文动画可见性推断任务运行；共享broker中的子方审批在父方空闲时仍可要求操作。首条输入的启动承诺跨空白页到Agent页交接，启动失败由原输入拒绝链路清除，不新建运行事实。

`WindowTitle`拥有动画时间原点、按状态及时间生成的标题和最后成功写入值；Working以300ms切换`[●··]`、`[·●·]`、`[··●]`、`[·●·]`，各帧使用相同字符以保持标题前缀总宽度稳定，NeedsAction固定显示`[?]`且不请求动画tick，Idle只保留原基础标题。宿主循环复用现有50ms活动tick唤醒，在同步审批和执行状态后、正文重绘判断外更新标题；标题自身不请求正文重绘，也不新增线程或独立执行循环。完成、失败及取消结束沿原状态收尾移除前缀，取消请求本身不提前变为Idle。

`TuiState`缓存会话显示名；进入会话、后台标题完成、手动改名后通过目录的轻量title读取刷新，不在绘制时扫描历史。正文无固定header；项目、模型与容量由现有composer状态行呈现，Queue单独位于其上方。终端标题设置被宿主禁用时仍能从输入区确认项目。
