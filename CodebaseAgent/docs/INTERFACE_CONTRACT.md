# Interface and Observation Contract

本文规定用户与操作者可见的输入输出、CLI/TUI、错误呈现和 Trace 边界；Turn 生命周期见[行为契约总入口](BEHAVIOR_CONTRACT.md)。

`/configure`的ChatGPT账号(SIWC)页提供Continue with ChatGPT、取消、保存注册选择、重登、断开与Manage usage；账号操作仅空闲进行。登录只接纳接入绑定和目录，不自动切换当前模型。仅身份登录成功时说明尚未开放共享额度，不能显示可用。使用后的模型区带ChatGPT计划标识；思考档位按实际目录，仅实际包含none时出现关闭选项，未知不伪造。首次计划使用提示需用户阅读确认，共享额度失败引导Manage usage，不编造余额或重置时间。授权URL只在等待页供手动打开，不进入Trace/历史/错误日志。

模型表单区分关闭、服务默认与开启思考，仅显示当前接入支持的真实档位及能力来源；自定义服务需要显式兼容声明。能力读取是用户触发的只读查询，保存、测试、使用和默认仍为独立动作。保存用于续接的思考状态不代表显示思考正文；当前界面不展示该正文，Trace也不得复制它。历史不满足新策略时明确拒绝应用并保留原运行选择，提示新建会话；完整策略与协议边界见[模型服务契约](MODEL_SERVICE_CONTRACT.md)。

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
- 正常`ask`和`trace`只组装真实模型服务；配置、默认选择和`--profile`以[模型服务契约](MODEL_SERVICE_CONTRACT.md)为准。确定性Model替身只用于测试，不是可选产品Provider。

### Local observability interaction surface

恢复已有 Thread 时，Agent 可以在新 Turn 开始前提供当前 model-visible History 的只读界面投影，并使用当前 Model adapter 对完整请求重新估算上下文。投影必须显式区分 checkpoint 替代的旧上下文和当前 Session；界面不得自行解析持久化日志、暴露 checkpoint 摘要正文或把 checkpoint 前原文表示为当前模型可见内容。

恢复界面的 Conversation 可以把 Thread 的完整持久事实投影成一条连续、可向上滚动的时间线，但该时间线不是 Model History。checkpoint 必须在原始事件顺序中显示为明确分割线；其前消息仍可供人查看，但不得重新进入模型上下文。未完成的 AssistantMessage、TurnFailed、Interrupted 与 `CallOutcomeUnknown` 必须带状态显示，不能伪装成已交付回答、成功工具结果或自动重试。

实时与恢复对话按Session/Turn组成工作过程组；一轮一组，工具按已接受调用顺序排列，最终回答独立显示。主对话保留问答、checkpoint、Session边界与必要异常标记。Thread store基于已有持久Call/Output生成历史工具投影，经Agent交给TUI；工具详情按SessionId与CallId配对，主对话节点与诊断侧栏共享唯一详情，参数和结果默认折叠，仅在本地展开。历史按Call的持久记录顺序及批次内顺序显示，明确区别于本次恢复动作与当前实时Trace；不补造旧排队、开始或完成事件，也不将Output保存顺序解释为工具实际完成顺序。查看历史不改变模型History、不回写Thread、不执行工具；实时事件不抢走用户主动选择的历史详情。

活动组运行时默认展开，单工具详情默认收起；正常完成且用户未主动查看、未离开尾部时自动收组，失败/取消默认保留简要列表。用户主动展开/收起优先，回到输入框或最新位置不清除手动选择。历史成功组默认收起，异常/中断组展开，不保存跨重启的展开状态，不恢复运行动画。无工具且无checkpoint的结束轮次不显示空列表。组内checkpoint保留实际顺序，折叠摘要仍提示上下文边界。

本地调用详情在已接受批次进入调度前发布一次，不等同执行开始；只有ToolStarted表示开始。节点分别显示等待、运行、成功、失败、拒绝、未启动取消及停止等待/结果未确认，Output不能覆盖更具体的Trace状态。正常完成但含异常调用时，收起摘要仍标明异常。

运行反馈显示在过程区域：实际模型请求期间显示正在思考，工具运行由节点表示，末个工具结束但尚无新请求时显示处理结果；重试、压缩和停止保留独立事实。输入框上方不重复运行文案，模型/思考配置、配置notice及空闲操作反馈保留；F3读取同一RunActivity详细状态。不生成模型进度说明、业务阶段或思考正文。

F6进入/退出活动焦点，↑↓选择组/节点，←→收起/展开，Enter切换；鼠标点击摘要沿相同节点身份切换。F4仍选择模型，Esc仍为运行中立即取消，不能复用作活动退出。滚动锚点包含条目、节点、字段和原文偏移；其他节点展开与窗口重排保持阅读位置，内容被折叠时退回节点摘要或组标题。

Agent回答正文（含恢复回答）可使用Markdown显示投影，用户输入、状态、错误及工具详情不解析Markdown。显示层保存消息身份、内容类型、原文、版本及交付状态，显示行关联原文位置；缓存依消息内容版本与宽度失效。标题、段落、列表、引用、强调、行内代码、代码块和链接按终端样式显示，代码保留缩进与有界软换行；表格按终端列宽对齐或在窄屏按字段展示，保留单元格文本及链接地址，生成行关联原始表格行位置；HTML和脚注保留可读原文，图片仅显示说明与地址，不读取资源。Markdown解析和样式不改写持久消息、模型History或Thread事实。

显示层通过独立 ModelContentObserver 接收正文快照，预览明确标为未交付；最终权威回答在原位替换，不能重复追加。Custom Chat/Responses、SIWC与固定SDK接入均已接正文快照；SDK新增接线本轮仅静态检查，动态验证待用户解除运行限制。Agent 绑定 thread/session/turn/step/attempt 作用域；TUI 通道只保留当前尝试最新快照，按约 30 Hz 消费，低频生命周期事实独立有序。重试和工具响应撤回候选；terminal 后不得复活，失败/取消保留最后候选为 Audit，成功只采用 Agent 已接受回答。空快照清除候选但不关闭尝试；明确 commentary/reasoning 不进入预览。正文快照不进入核心 Trace、History 或 Thread，不能推进工具执行或交付。Responses 预览从公共 Session 已解析状态投影，不另建 SSE 解析器。现有 Custom Responses Off 完整结果仍保留原正文聚合语义（含 commentary），本次仅过滤预览，不改变最终投影或 History。

- `tui` 使用与 `ask`、`trace` 相同的 Agent、Repository Binding、Provider 和 Thread 恢复契约；它不得实现另一套生命周期、History 或工具循环。
- 一次打开的 TUI 会话只持有一个 Session，并在前一 Turn 到达终态后顺序接受下一问题。Turn 运行期间输入区不可提交新问题；`Esc` 可请求协作式取消，进程强制终止仍按崩溃恢复处理。
- `tui --repo <root>` 创建临时 Thread；持久场景继续先用 `thread create`，再由 `tui --resume <thread.jsonl>` 打开。恢复必须创建新 Session，并在新 Turn 事件之前展示恢复后的模型可见 History 条目数、新 SessionId 和本次实际发生的恢复动作；不把旧对话正文复制成当前 Session 对话。
- Agent 先把 TraceRecord 追加到当前 Turn 的内存 Trace，再按同一 EventSequence 交给进程内观察者。观察者只是实时投影；接收端关闭或渲染失败不得改变 Turn 结果、History、Thread 事实或 Trace 顺序。
- 等待阈值在计时器实际到达时立即产生 `ModelWaitThresholdReached`；它必须先于同一请求后续的成功、失败或期限终止事件，不能在模型返回后补记。该事件仍不表示 Provider 已失活。
- 顶部仅一行：品牌/仓库在左，容量/压缩状态居中，观察控制在右；窄屏缩短容量文字与观察按钮，不换行。日常状态条右侧只显示独立名称与实际思考策略（关闭/默认/开启或真实effort），不得拆解identity字符串或重复协议/backend。详细身份保留F3。窄屏按列宽裁剪名称并保护策略/观察点击区域，不改变事实计量或最小终端尺寸。
- 对话区可以显示当前 Session 中的用户问题、最终回答和稳定用户错误；控制时间线只显示低敏感 Trace 与恢复动作。工具参数和有界 Output 可以由本地详情投影按显式展开显示，但不得因此写入核心 Trace、持久 Thread 之外的新事实源或底层诊断。
- 对话区是默认阅读视口，不要求先离开输入区取得焦点：输入区保持焦点时，即使 Turn 正在运行，`PageUp`/`PageDown` 仍按实际视口高度翻阅；`Ctrl+Home`/`Ctrl+End` 全局跳转首尾。视口位于底部时随新增内容继续跟随；用户向上阅读后保持当前位置，直到主动回到底部。鼠标滚轮按指针所在的 Conversation、Timeline 或 Local detail 区域路由，不改变 Agent 生命周期或事实状态。
- `Ctrl+Q` 只在没有运行中 Turn 时退出；`Ctrl+C` 可在运行中退出 TUI，不伪造取消终态，未完成的持久 Turn 下次打开时按中断恢复。TUI不包含Provider token流、代码编辑器或Shell；模型管理仅可按显式操作打开应用配置的系统编辑器。取消不改变自动压缩的事实所有权，TUI只投影Agent已发布的状态。

### Managed TUI conversation shell

模型选择、思考选择及接入配置视图采用居中的模态弹窗：原对话背景继续绘制并弱化，弹窗尺寸按内容与终端可用空间收缩，列表、表单和确认页使用一致的标题与内边距。弹窗期间输入仍由原管理页面独占，背景输入光标隐藏；关闭后继续使用原草稿及阅读状态。该呈现规则不改变配置提交、模型应用、测试、默认设置或既有按键与返回语义。

工作模型选择弹窗打开后搜索框直接接收键入与粘贴，内容变化立即过滤本地已接受模型；原生光标按终端显示列定位，长输入保持编辑位置可见。支持该指令的终端在搜索页显示闪烁竖线光标，离开及退出还原用户默认形态。模型与思考列表接受滚轮、鼠标悬停及左键点击：悬停只提供候选背景反馈，点击沿用对应选项的Enter路径；滚轮移动列表视口，上下键移动候选并保持可见。分组标题与弹窗外部区域不可选择，鼠标命中以实际绘制后的可见行映射为准，过滤和滚动不得沿用错误行身份。管理页仍隔离背景事件；这些交互不改变模型应用、认证或配置语义。

模型行分别标明不适用或能力未确认，不把适用性问题显示为缺凭据。原Provider显示名·模型显示名·协议详情保持；闲置提示行可显示当前上下文/输出预算及服务上限，区分目录、官网参考和未确认，超长按列宽尾部省略。操作、目录和记忆错误优先于预算提示，窄窗口不扩大页脚。

选中SDK模型后F5刷新所属服务，显示获取中状态且禁止重复发起；Custom不新增刷新入口。正常高度额外一行显示目录最近成功接受资料的相对时间，旧cache无时间保持未知，官网核对日期单独注明；时钟倒退不伪装成刚刚更新。错误仍优先，空间不足时省略时间行，不强行展示全部信息；所显示服务须与刷新目标一致，不把另一服务的时间贴到当前Custom模型上。

所选模型有资料问题时，在当前选择器显示问题序号及安全字段说明，PgUp/PgDn逐项阅读，不修改搜索或模型候选；切模型、改搜索或资料问题变化后重置阅读位置。正常高度保留三字段详情、预算/错误、问题、更新时间和操作提示，小窗口按优先级降级；操作/目录/记忆错误仍优先。资料缺失不制造错误，实际值与官网参考不同提示采用目录，不引导修改密钥或跳回配置。

工作模型搜索按模型显示名称或接入显示名称进行不区分大小写的子串匹配；协议、backend及完整身份说明不参与匹配，避免`chat_completions`等公共字段让无关模型命中。空搜索仍显示全部可见模型。

应用配置来源、显式覆盖及凭据规则以[模型服务契约](MODEL_SERVICE_CONTRACT.md)为准；CLI/TUI/恢复入口共用选定文件，不从`--repo`搜索。`tools.parallel_limit`默认2；`tools.execution_capacity`默认max(2, 批次上限)，两者必须为正整数且执行容量不能小于批次上限。核心Agent仅接收限制，不依赖配置文件格式；调度参数不暴露为命令行开关且仅启动生效。配置不写入持久Thread，托管TUI在会话循环外持有共享执行域。

- 托管启动按显式profile→显式默认→作用域有效的最后成功工作模型选择，思考偏好沿原规则恢复；失败/取消/current投影发布不更新最后选择，不回退到任意服务。无参数启动以规范化后的当前目录作为 Repository Binding，先进入空白 TUI；空白退出不创建 Thread，也不要求 Provider 凭据。
- 模型管理、SDK/自定义接入、默认/当前分离、表单保存与坏配置修复遵循[模型服务契约](MODEL_SERVICE_CONTRACT.md)。F4或`/models`为日常选择器，按接入名称分组、搜索，模型→实际思考→Enter直接回对话，不另弹普通切换确认；Esc逐级返回保持旧选择。详情显示Provider显示名、模型显示名、接入协议，超长按列宽尾部省略。`/configure`独立打开SDK/Custom分类的Provider配置入口，已配置项末尾显示绿色勾选；SDK仅输入API key，Custom精简表单配置单个明确模型并可测试草稿。模型选择器无F2配置跳转，Provider无F3旧高级向导；配置保存或关闭直接回原对话。Ctrl+O文件页返回原Provider页面并保留草稿。对话的F2观察和F3详细信息保持各自原职责。无模型或配置读取失败不要求先装配Agent；非交互入口不自动转入TUI。问题在Turn开始前被认证拒绝时保留草稿，不向对话投影追加伪用户消息。
- 应用外壳在平台本地应用数据目录中按 Repository Binding 管理 JSONL Thread，状态不得写入绑定仓库；目录不可用时稳定失败，不回退到仓库内。
- `/sessions`、`/session`、`/list`、`/resume`、`/continue` 只打开当前 workspace 的会话列表；`/new`、`/clear` 在已有对话内容时进入新的空白态，已经为空时保持不变，不创建持久记录或重置模型。`/models`、`/model`及`/configure`也为本地命令，不进入模型History。
- 托管 TUI 输入以 `/` 开头时展示按前缀筛选的本地命令候选；方向键只改变候选选择，确认候选只填入命令，完整命令的提交才执行，补全操作本身不创建 Turn。
- 新空白态只在首个普通问题提交前校验 Provider 并创建持久 Thread。会话切换只在 idle 时发生：先结束旧 TUI 并释放旧 store 锁，再恢复目标 Thread，且必须生成新的 SessionId。
- 会话删除使用连续两次D（大小写均可）确认，第一次显示选中对象及不可恢复提示；确认期间只接受D执行或Esc取消，Enter、移动及鼠标不切换目标。运行中的对话、取消后工具尚未实际退出的对话及其他进程实际持锁的Thread拒绝删除。当前对话空闲时允许删除：先释放本进程store，成功后回到默认空对话并保留仓库和模型；失败保留原记录并尝试恢复原会话，恢复失败明确提示，不伪装删除成功。损坏日志作为不可恢复条目隔离显示，但可在取得独占协调锁后确认删除。
- 会话列表初次打开优先选中当前项；删除其他项后列表保持打开，优先保留选中路径，目标消失时选同位置后继、无后继选前项。失败退出确认态，重试需重新按两次D。鼠标单击选中可见行，Enter打开；关闭列表或移动选择清除过期操作提示。标题和搜索不属于本轮范围。

## Error presentation boundary

- Model adapter 将供应商或测试模型的原始失败规范化为稳定的模型错误分类，并可附带安全HTTP状态或稳定网络类别（超时、连接、请求、其他）；诊断不解析、保存或透传供应商错误正文，不从网络错误字符串提取URL到提示。
- 对可安全区分的协议失败，Model adapter 同时提供低基数稳定原因码；当前包括空响应、缺失终止事件、不完整工具身份、畸形工具参数、同批重复 ProviderCallId 和 Provider 响应解析失败。原因码不得包含供应商原始正文。
- Agent 根据模型错误结束 Turn，并保留分类和诊断原因；不得把失败伪装成正常回答。
- Interface 基于稳定分类、安全事实和已确认的接入作用域生成用户提示，区分正式请求、连接测试与目录获取。SDK只有精确官方HTTPS端点才使用对应厂商语义，Custom及覆盖地址使用通用提示；HTTP403不确定表示密钥错误，404不确定表示模型不存在，Token Plan429保留频率/套餐限额的歧义。不直接展示底层诊断、供应商message、请求或认证信息。
- 底层诊断保留在 TurnError 供受控开发排查；核心 Trace 只接收稳定分类和安全原因码。面向用户的提示、操作者事件与原始诊断不能相互替代。
- 安全事实只补实时错误提示，不改变Agent重试、取消、期限或Thread失败格式；历史恢复沿既有分类显示。提示指向现有操作入口，不自动跳转、切换模型或修改配置。
- 配置反馈基于提交结果类别，不解析文案作控制。需共享确认时列受影响项、说明尚未保存并提示再次保存；普通错误不触发此状态，确认范围及编辑失效规则遵循[模型服务契约](MODEL_SERVICE_CONTRACT.md)。Provider版本冲突提示Ctrl+R，文件页提示r；原错误与凭据清理告警同时保留。保存失败不得被同草稿旧测试结果遮蔽，修改后仍按revision筛选测试反馈；长影响列表在弹窗内可滚动阅读，背景及字段选择保持隔离。

## Minimal trace boundary

### Parallel batch scheduling observations

工具批次使用现有 Thread/Session/Turn/Step 作用域标识；当前每个 Step 只有一个工具批次。每个 Call 进入调度队列时记录一次 `ToolQueued`，包含 1-based 批次位置、Shared/Exclusive 能力、当前批次并行上限和共享执行域容量。入队不意味着已阻塞，不用它推断实际等待时间或等待原因。

执行层成功接受工作后记录 `ToolAdmitted`，携带本批次在途调用数，再发布既有 `ToolStarted`。这表示 Harness 已接纳并派发工作，不是工作线程获得 CPU 的时间戳。在途数包含尚未被 Agent 接收结果的调用，不等于执行域的实际运行线程数。未启动取消和执行层拒绝均不得生成准入/启动事件。

`ToolFinished` 按 Agent 接受真实结果的顺序发布，`OutputRecorded` 按稳定 Call 顺序发布。前者不证明结果已经落盘。取消时继续使用 `ToolSkipped`/`ToolAborted` 分类，拒绝使用 `ToolRejected`；所有事件通过 call_id 关联入队能力与批次位置，不重复保存工具参数或正文。CLI JSON 和 TUI 时间线投影这些事件，Trace 不作为持久恢复输入，不回流 Model，也不进入 ask 的回答正文。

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

活动视觉：展开的运行中过程组标题只显示过程/调用数量，动态阶段仅在末尾显示；折叠时标题保留阶段，完成/异常事实不省略。工具摘要按箭头、状态点、动作、路径或查询、异常说明分别着色；成功不重复写“成功”，失败、未执行、取消与结果未知仍以文字区分。思考等待整段文字与运行中工具状态点可作 2.8 秒灰白呼吸，颜色最低保持可读；正文出现或工具执行时隐藏思考尾行。动画仅更新可见绘制副本，不修改消息版本、滚动锚点、未读计数或 Agent 状态。
