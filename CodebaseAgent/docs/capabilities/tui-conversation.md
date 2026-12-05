# tui-conversation

## Quick Read

长粘贴（至少3个逻辑行或超过150个Unicode字符）默认折叠为行数/字符数标签；单击或光标定位后Alt+Enter展开编辑，拖选/删除按块，复制与提交还原全文。展开不自动折回；见[输入契约](../contracts/INTERFACE_CONTRACT.md#queuesteer-client-delivery)。

终端粘贴支持 Windows VT 整段 Paste、实际 Ctrl+V 快捷键的异步剪贴板读取，以及 Codex PasteBurst 按键流回退；多行内容留在草稿，普通提交仍由后续 Enter 触发。识别边界见[输入契约](../contracts/INTERFACE_CONTRACT.md#queuesteer-client-delivery)，真实 ConPTY 与应用回归证据见[交付记录](../archive/2026-10-29-paste-burst.md)。

- **id**: `tui-conversation`
- **name**: TUI 对话、输入交付与会话管理
- **summary**: 展示实时及恢复对话、工作过程与工具详情，提供文件／目录路径补全，协调 Queue/Steer 和 workspace 会话切换。
- **scope**: 对话投影、输入状态和本地管理外壳；模型接入弹窗与选择能力归 [model-services](model-services.md)。不生成运行时或持久化事实。
- **entry_points**: 无参数启动、`codebase-agent tui`、`cargo cba <repository-path>`、Enter/Tab/Esc、会话命令、`/fork`、`/permissions`、`/compact`及`/agents`/`Ctrl+G`
- **shared_with**: `agent-runtime`、`durable-thread-recovery`、`cli-views`、`model-services`、`subagents`
- **check_on_change**: 会话/渲染 CV-009；托管生命周期 CV-010；Queue/Steer CV-011；反馈归属见 Scoped UI feedback；权限弹层/工具审查状态见[权限选择与审批呈现](#权限选择与审批呈现)。
- **evidence**: [实现与具名回归](evidence/tui-conversation.md)；执行和体验记录见文末历史入口。

CV 编号沿用原 cli-views 的稳定引用，不重新编号。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `/agents`、`Ctrl+G`、底部协作摘要 | 查看当前父方的直接子方列表及只读子对话 | `src/tui/collaboration.rs` — `CollaborationUi`、`snapshot_view`；`src/subagent_tools/view.rs` — `CollaborationView` | 不切换执行Session；唯一交互规则见[协作导航契约](../contracts/INTERFACE_CONTRACT.md#read-only-collaboration-navigation) |
| `/edit`、Alt+↑ | 本地编辑最后一条已提交用户输入；保留进入前的普通草稿，Esc 无损取消，Enter 明确重发 | [持久编辑契约](../contracts/PERSISTENCE_CONTRACT.md#编辑最后一条已提交输入) | 活跃时只在确认后停止旧运行。保留可验证的原附件，不提供新的终端选图器，不能默默少图或换模型。 |
| `/fork`、`/fork history` | 从当前对话最新已结束的普通轮，或由列表指定一个含该轮的历史分支 | [共享分叉契约](../contracts/PERSISTENCE_CONTRACT.md#正式会话分叉) | 空闲成功进入新分支；运行中仅可选有持久终态的历史点，原会话继续工作。终端保持原会话并给出可在 `/sessions` 重开的新分支。目录不分叉，不发送模型请求。 |
| `/compact` | 在已有会话主动请求模型压缩；运行中Tab显式排队 | `src/tui.rs` — `UiAction::Compact`、`begin_compaction`、`finish_compaction`；`src/tui/steering_tests.rs` — `closed_turn_retry_cannot_overtake_an_earlier_queued_compact` | 本地动作，不发送命令文本或伪造回答；队列、失败、取消与恢复归[交付契约](../contracts/INTERFACE_CONTRACT.md#queuesteer-client-delivery) |
| `tui` | 用户需要在同一 Session 连续提问并实时观察运行 | `src/main.rs` — `CliArguments::parse`、`run_managed_tui`；`src/tui.rs` — `TerminalHost` | 主对话、工作过程和本地按需工具详情展示 |
| `tui` 运行中 `Esc` | 用户请求取消当前 Turn | `src/tui.rs` — `EventReader`, `run_loop` | 输入读取独立于工具调用；Agent 决定停止点与终态 |
| `tui` 中 `Ctrl+C` | 有选区复制，无选区退出 TUI | `src/tui/selection.rs` — `selection_copy_key`；`src/tui.rs` — `TuiState::handle_key`, `run_loop` | 复制不提交输入；退出不伪造取消终态，持久 Thread 下次按中断恢复 |
| 无参数启动 | 用户进入当前目录的托管会话外壳 | `src/main.rs` — `run_managed_tui`；`src/conversation_catalog.rs` | 空白退出不创建 Thread；本地命令列出、新建、切换或确认删除当前 workspace 会话 |
| `/settings` → 新对话默认权限 | 保存全局新建初值 | `src/tui/settings_panel.rs`、`ModelManagement::set_permission_default` | 三档选择、Full确认及保存反馈；不改当前Thread或进程临时默认 |
| `/permissions`与人工审批的`d` | 主动选档，或查看当前申请的完整参数/来源 | `src/tui/permission_approval.rs` — `PermissionModePanel`、`PermissionApprovalPanel` | 选档不发送模型消息；详情返回不提交审批决定，操作见[审批指南](../guides/permission-approval.md) |

`EventReader` 的合成输入测试验证了 UI 主循环尚未消费事件时，取消信号已经送达；真实终端按键和 Provider 远端停止没有被这项测试宣称覆盖。

界面语言、产品文案与语言设置归[国际化能力](internationalization.md)；本页示例中文不限定当前语言。

## Current Rules

### 子方协作只读查看

根会话可用`/agents`、`Ctrl+G`或底部摘要查看直接子方列表，搜索并进入只读详情；信息、错误诊断、活动和工具详情沿现有终端阅读方式展开。前景导航保留父方执行、草稿及阅读状态，不将子方切成可输入的普通会话。入口、按键、审批优先级与刷新接纳的唯一规则见[协作导航契约](../contracts/INTERFACE_CONTRACT.md#read-only-collaboration-navigation)，数据范围与未知状态归[Subagent能力](subagents.md)。实现入口为`src/tui/collaboration.rs`的`CollaborationUi`、`snapshot_view`及`src/tui.rs`前景路由。

刷新消费类型化只读快照，工具、过程、来源消息、checkpoint与终态来自子方自身事实；没有正文或不可读时不生成虚假对话。活跃水位及离线尾部边界见[持久契约](../contracts/PERSISTENCE_CONTRACT.md#只读展示快照)。实现和体验证据归[交付记录](../archive/2026-11-10-subagent-collaboration-ui-delivery.md)，不将H5原型确认等同于正式TUI用户验收。

### 权限选择与审批呈现

`/permissions`在空白页和当前对话均提供紧凑选档；当前标记与待选光标分开，Full使用独立确认。人工申请默认显示宿主实际资源范围和申请理由，危险命令保留原命令及独立宿主风险；完整技术参数和精确来源在d详情中查看。摘要、决策与帮助分区留空行，长正文有滚动提示，小窗优先保留选中决策。布局和键鼠归属的唯一规则见[界面契约](../contracts/INTERFACE_CONTRACT.md#permissions-and-approvals)，模式/资源授权归[命令与权限能力](restricted-commands.md)，操作见[审批指南](../guides/permission-approval.md)。

Auto审查以对应工具节点的临时“审查中”呈现，不进入人工模态层；转Ask请求仍使用人工界面。正常拒绝、审查失败、超时及策略禁止的显示消费结构化receipt，不改变原始结果或启动事实。子方工具在所属协作只读详情中展示，不能投射到父方同号工具节点；身份投影及取消边界仍遵守上述界面契约。

[证据：权限选择与审批呈现](evidence/tui-conversation.md#权限选择与审批呈现)。

### 文件路径引用

输入框支持`@路径片段`的文件／目录候选；选择后插入普通相对路径文字，继续沿现有提交、Queue／Steer、草稿及会话恢复链路，不自动读取文件正文。候选首行显示忽略项模式，F9可在本次打开中包含被忽略文件，关闭恢复默认；切换清空旧候选、按新模式重扫，活动Turn仍暂缓新扫描。搜索通过当前绑定工作区的受权限访问视图执行，不授予额外读取能力。候选过滤、资源上限、空闲扫描和运行期缓存、键盘确认及错误反馈的唯一规则见[文件引用契约](../contracts/FILE_REFERENCES_CONTRACT.md)。本轮确定性回归不替代用户终端体验，实际交付与体验状态见STATUS。

[证据：文件路径引用](evidence/tui-conversation.md#文件路径引用)。

### Scoped UI feedback

本地操作回执经公共 `notify_local` 入口进入当前视图历史：普通通知使用紧凑弱化提示，紧急本地错误使用错误样式，与 Agent 发言区分。输出中的普通通知在已提交消息／安全采样边界或 Turn 终止后排队释放；显示与待显示通知均不写入 Thread，不进入模型上下文，不因恢复会话重新出现。布局和复制沿用 Conversation 投影，输入操作错误也进入公共消息区，不相互覆盖。

此入口独立于 Skills；Skills 操作回执是当前接入调用方。输入提交校验、未知命令和弹窗局部错误仍保留原有归属，持久运行错误与恢复记录仍由原事实投影。当前不新增刷新行为或文件监控。

公共消息基础 `tui/display_messages.rs` 同时承载持续操作与持续状态。持续操作以视图作用域句柄开始、更新、结束，保留同一条目，拒绝跨视图和终态后的迟到更新；未到展示边界时合并最新内容。“正在思考”等由 RunActivity 适配为可替换／撤下的公共状态槽位，保持过程内的位置；独立 `tui/text_animation.rs` 提供文字从左向右的拖尾扫光，工具标记和文字外装饰静止。Agent 空闲时的本地操作也可驱动重绘，动效不修改内容版本或复制源文。持续操作 API 由确定性测试覆盖，本轮没有为展示它而新增真实长任务入口；运行状态迁移为实际生产接入。边界见[公共生命周期设计](../architecture/shared-message-lifecycle.md)。

命令与普通输入按首个`/名称`词元区分：词元内部还有`/`时作为路径文本发送，例如`/D:/Program/project/file.md 请解释`和`/Users/example/project/src/main.rs`；不按盘符、扩展名或文件是否存在特判。原始输入以前导空格开始时明确按普通文本发送，包括` /models`；多行输入保持普通文本语义。正式命令和别名仍由现有命令表分发，未知命令提示只引用命令词元并保留完整草稿。行为边界见[输入契约](../contracts/INTERFACE_CONTRACT.md#input)。

[证据：路径与命令分发](evidence/tui-conversation.md#路径与命令分发)。

左下角通用文本已移除，右侧模型显示保留。会话操作失败与确认由会话弹窗承接；输入拒绝和未知命令保留草稿，完整错误进入公共消息区，支持滚动/复制。配置详情留在现有配置页，有效设置变化在新Turn自动采用，缺认证、已删除绑定或无效文件阻止新Turn，当前轮不受配置保存干扰；运行中模型命令拒绝进入公共消息区并保留输入。切换模型不删除本次视图已显示的操作错误，恢复失败不恢复旧对话。F2/F3及专属侧栏、导航、元数据展示已删除。

[证据：操作反馈与历史验证](evidence/tui-conversation.md#操作反馈与历史验证)。

### CV-009: TUI is a sequential Session projection

一个打开的 TUI 会话持有一个 Agent Session；托管外壳可在空闲时切换会话。同一 Session 不并发启动多个 Turn；运行中输入由 Queue/Steer 交付策略处理，见下文对应能力。Session 未因持久化失败停止时可继续提问。

对话区显示问题、回答和稳定错误；内容按终端单元格宽度换行，超过可视区域时显示垂直滚动条，并把滚动位置约束在有效范围内。

消息间隔按实际可见块生成，空的结束过程不额外占行。配置轮询无变化时不请求重绘；静态同位置帧不发送光标命令，真实字符变化时先隐藏、绘制后定位再显示，同步输出覆盖完整帧。普通输入沿用终端原生闪烁，不按Agent运行状态人为切换节奏。实现与验证边界见[真实终端反馈诊断](evidence/tui-conversation.md#真实终端反馈诊断)。

Conversation 是默认阅读视口：即使 Turn 正在运行，也可按实际视口高度翻页；首尾跳转全局可用。底部状态随新增内容跟随，向上阅读后保持位置。鼠标滚轮按指针所在区域滚动主对话或当前弹窗；主界面不再有Timeline焦点或Tab切换目标。

时间线显示低敏感 Trace，工具参数和有界 Output 默认折叠并只在本地按需展开。

运行中 `Esc` 协作式取消当前 Turn；无选区时 `Ctrl+C` 退出 TUI，不提交取消终态，持久 Thread 中的未完成 Turn 在下次打开时按中断恢复处理。`Ctrl+Q` 保留为空闲时退出。有选区的复制优先级见下节。

#### 选择与纯文本复制

Windows 原生纯文本复制覆盖当前输入草稿、对话可见内容，以及已接入的模型详情只读文本。鼠标拖选、双击词和三击逻辑行建立选区；Ctrl+C、Ctrl+Insert 和有选区时的右键显式复制。远程剪贴板、富文本、图片和配置编辑字段不在此范围。

没有选区时，右键读取系统纯文本并插入当前可编辑的对话输入框光标位置；右键输入框可切回输入焦点，不移动光标。其他主界面区域要求已有输入焦点，模态窗口不穿透粘贴。沿用普通粘贴的换行、Tab 和控制字符处理，只编辑草稿，不发送或执行命令。复制与粘贴共用一个后台请求槽位；粘贴不显示消息，空内容、忙或读取失败不改变草稿。读取期间编辑、移动光标、切换视图或失焦使旧结果失效。

拖选超出当前文本区上下边缘时自动滚动；鼠标停住仍继续，松开、失焦或到达内容边界后停止。模态遮挡时只能选择最上层已接入的只读文本。

输入命中和移动以字素边界为准；插入、粘贴、Backspace/Delete 替换已有选区，普通 Left/Right 收拢到相应端。选择和复制不改草稿、不发送输入，不改变 Queue/Steer 或持久消息。复制成功仅解除仍匹配的选区，失败保留文本及选择；迟到结果不得清除新选择，即使文本与范围相同。

对话复制可见语义文本，不包含角色标记、背景填充、代码框线等装饰；视觉软换行不变成硬换行，真实换行与代码缩进保留。折叠工具详情不进入载荷。工具摘要拖动用于选择，静止点击释放后才展开/收起；不重新引入活动焦点模式。

选择中的对话/详情固定文本版本，窗口改变宽度时按该版本重排，Agent 的运行事实继续接收。剪贴板由有界后台请求执行，不在 UI 线程等待 OS；复制不显示消息提示，成功取消选中，忙或失败保留选区供重试；退出不等待被阻塞的写入。无选区退出及 Esc 取消语义不被复制接管。

[证据：选择与纯文本复制](evidence/tui-conversation.md#选择与纯文本复制)。

#### 用量查看

`/usage` 是按需本地命令：仅投影当前对话最近一次已接受请求和持久累计用量的内存快照，不创建 Turn、不采样模型、不写入 History 或持久记录。Turn 运行中也可使用，提示由公共本地通知入口排到安全边界显示，不改变状态行。

会话行标注`（主线程）`，只聚合主线程普通已接受样本；压缩事件本身不计入，压缩摘要进入后续上下文；子 Agent 用量属于独立会话，不并入主会话总计。上次请求行标注为诊断，使用同一公式处理最后一个已接受样本。计费输入按`uncachedInput + cacheRead + cacheWrite`计算（`uncachedInput`为供应方输入减去缓存读写后下限 0），缓存命中率为`cacheRead / billedInput`，显示一位小数并注明分母为计费输入。缓存写大于 0 时显示独立`缓存写入`字段，缺失或为零时不显示；缺失 cacheWrite 按 0 参与计算，不妨碍会话命中率。缓存读未报告时显示“未报告”，不当作零；缓存合计大于供应方输入时显示“数据异常”且不计算负值；计费输入为零时不显示百分比。失败或未接受的尝试不计入。同一 Thread 恢复累计和最近一次已保存的主会话样本。已有日志缺少完整计量时，按下文的[持久恢复规则](#对话用量显示)标明边界。该视图不计算费用或节省金额。

自动化回归覆盖本地命令、运行中排队、计费输入公式、缓存写缺失/零、主线程与子 Agent 隔离、压缩事件排除及三语渲染。

#### 恢复与历史阅读

恢复持久 Thread 时，Conversation 使用 Thread store 的持久事实投影，显示旧 Session 消息、checkpoint 分割线、未交付助手消息、失败、取消、中断及未知工具结果。

工具在主对话按持久Session/Turn进入过程组；历史成功组收起，异常组展开，工具详情默认折叠，按 SessionId 与 CallId 配对并共享唯一存储；历史事实、本次恢复动作和当前实时事件分别标识，历史顺序来自Call持久记录及批次顺序，不冒充旧Trace重放或完成时序。

主动阅读历史详情时，新事件不替换选择。

展示不是 Model History；checkpoint 前消息和工具仍可供人查看，但不重新进入模型上下文。

TUI不解析JSONL；主会话工具节点仅在用户展开后显示参数和有界输出，不展示checkpoint摘要正文。恢复时显示新的 Session 边界，Agent 使用当前 Model adapter 对重建后的模型请求重新估算 token，立即提供 Estimated 仪表。

Conversation 默认定位末尾；滚动条支持点击轨道和拖动滑块，松开鼠标左键结束拖动。布局按消息身份、内容版本及可用宽度缓存，单条消息在原位更新也使布局失效；未变化的历史消息复用渲染结果。阅读锚点指向原文位置，语法归一化文本按源事件范围定位，键盘及滚轮导航继续可用。

诊断时间线已退役；RunObservation/Trace仍服务主对话工作过程、工具状态与容量计量。恢复修复动作显示为公共本地提示，持久事实与工具详情仍来自原恢复投影。

#### 正文与终端呈现

非正常交付状态行采用正文列对齐的普通字重说明，不重复角色标题；仅未交付限定词使用警示色，提交/生成过程与取回提示为灰色，确认交付后状态行消失。具体交付与操作语义沿用原规则，见[界面契约](../contracts/INTERFACE_CONTRACT.md#visual-grouping)。

正常问答使用首行身份标记与统一正文列，用户消息使用带上下内边距的整行淡背景，耗时贴近回答；非正常交付状态继续明确显示。工作过程组标题固定为中性的名称与调用数量，不显示结局后缀；工具状态由形状、颜色与文字共同表达，名称/对象/状态文字普通字重同色，仅状态标记着色。摘要续行与灰色详情采用两列组内缩进，节点执行信息与展开行为保留。具体规则归[界面契约](../contracts/INTERFACE_CONTRACT.md#visual-grouping)，验证见[消息呈现证据](evidence/tui-conversation.md#消息呈现)。

语言弹窗按选项与错误测量高度，通常无错误为11行；元信息与选项、选项与操作之间各留一行，左右各留两列。极窄或低窗口先缩减装饰，保留可辨识选项、可滚动错误和退出提示，绘制与命中共用区域。普通设置页及其他弹窗沿用原布局；多行输入、待发与底部帮助不变。见[语言弹窗证据](evidence/tui-conversation.md#第二轮视觉调整)。

回答中的带语言代码块使用内置syntect语法/主题着色，再沿用既有原文glyph与换行路径；未知/无语言及行内代码保持原配色。跨行语法状态限定在单个代码块，保留空行、缩进、连续背景与UTF-8原文锚点，不读取外部语法文件，不作用于用户输入、状态或工具正文。

Agent回答（含恢复回答）正文使用pulldown-cmark的Markdown投影：标题、段落、列表、引用、粗体/斜体/删除线、行内代码、代码块、链接与任务列表以终端样式显示；代码带语言标签、连续背景与结束标记，保留空行、缩进并软换行。表格按Unicode列宽对齐及Markdown对齐方向排列，列宽不足时按记录/字段展示；单元格内语法转可读文本，链接地址保留，生成行关联原始表格行位置。HTML与脚注保留可读原文；图片显示说明与地址，不读取资源。用户输入、错误、状态和工具详情不解析Markdown。

内部显示预览与最终回答共用消息位置，支持原文快照更新、未交付标记和最终替换；Custom Chat/Responses、SIWC与固定SDK接入共用正文预览通路；预览不进入模型History、Thread或核心Trace。

多行输入超出显示高度时，在卡片底部显示可见行范围及总显示行数；草稿和光标编辑语义不变。会话弹窗分离标题与操作提示，标明当前/不可恢复记录，空列表提供返回提示；工具详情的身份、工具及参数/结果标题使用不同强调，错误结果标题使用错误色。

至少16行且无弹窗时，底部帮助区使用两行预算，快捷提示紧接输入卡片；行数提示在卡片内部显示，不改变卡片与快捷提示之间的间距。输入几何与行数提示由同一计算供绘制和编辑消费，三语、窄屏、反馈占高及低窗口边界见[底部间距证据](evidence/tui-conversation.md#底部间距)。

主布局使用具名区域；输入测量、绘制和键盘编辑共用正文列宽规则，正文、反馈、提示与光标位置统一派生。对话换行、可视行数、绘制、动画可见范围和内容点击共用内容矩形。缩放后保留宽字符编辑与原文阅读锚点，输入外框点击仍只切换焦点，不定位文本光标。见[共享几何证据](evidence/tui-conversation.md#共享几何)。

[证据：表格、输入溢出和详情](evidence/tui-conversation.md#表格输入溢出和详情)。

终端标题在任务运行或首条输入已承诺启动时，以300ms节奏显示固定三格圆点单向循环前缀`[●··]`／`[·●·]`／`[··●]`，每帧使用相同字符以减小比例字体下的标题位移；真实人工审批优先显示静态`[?]`，包括父方空闲时的子方审批。普通弹窗、历史滚动和只读协作导航不改变运行事实。标题更新独立于正文重绘，结束或启动失败后恢复基础标题，退出保留原有标题恢复机制；规则归[终端标题契约](../contracts/INTERFACE_CONTRACT.md#终端标题容量与快捷键)，实现与验证入口见[标题动效](evidence/tui-conversation.md#标题动效)。

TUI投影最近一次`ContextTokensMeasured`：输入框上方状态行右侧显示当前token、输入容量与百分比，与模型信息并列，窄屏先缩短容量；不再展示F3阈值、来源及固定指导。压缩生命周期事件改变接近阈值、压缩中、失败或压缩后新估算的展示状态，`/new`创建空白会话。TUI不访问History重新计量，也不拥有压缩决策。

问题输入框以终端显示列而不是 Unicode 字符数量定位光标；中文等宽字符按实际列宽计算。输入长于可见区域时保留能够完整容纳的末尾字符，避免光标与正在输入的位置分离或落入右边框。

界面使用固定中性深色底色、独立面板层及左右留白的输入卡片；正常高度在右侧模型信息与输入框之间留一行空白，低于16行的窗口压缩此间隔。帮助区在普通高度以三行为预算，并按上述底部空白规则压缩；短窗口降为两行或一行，按宽度选择完整快捷键提示。程序只绘制终端字符网格，宿主 padding 与配色由终端管理。

[证据：终端布局与帮助](evidence/tui-conversation.md#终端布局与帮助)。

[证据：会话投影、恢复、正文与滚动](evidence/tui-conversation.md#会话投影恢复正文与滚动)。

#### 工作过程与消息流

活动交互：一轮一个过程组，调用节点消费真实事件；已接受但未启动就被取消/拒绝的调用仍有名称和参数。工具详情独立展开，正常完成按阅读/手动保护决定收组，异常摘要保留；鼠标摘要点击按条目/节点身份切换，保留手动选择保护，不抢输入焦点或强制停止跟尾。主对话不设活动专有键盘焦点，F6无绑定操作，方向键/Enter沿用输入及其他区域的原义。Esc取消与`/models`模型选择保持原义。

正在思考、重试、整理上下文、处理结果和停止反馈进入过程区域，左下角通用状态文本移除，右侧保留当前模型；操作反馈回到所属界面。

正文预览出现后显示“正在生成回答”，替换思考等待尾行；重试/工具响应清除候选，失败或取消保留 Audit，最终权威回答原位交付。

明确 commentary/reasoning 不进入最终回答预览：commentary 走独立过程预览，reasoning 不向用户显示；晚到 phase 可清空此前未知类别候选；固定SDK接入复用同一正文预览生命周期，真实服务覆盖范围见[模型协议能力](model-protocols.md)。

[证据：活动组交互](evidence/tui-conversation.md#活动组交互)。

过程回复在同一工作组中展示：Responses 明确 commentary 在生成期间逐步更新，完整响应接受并提交后由 `AssistantProcessMessageCommitted` 原位确认，重复消息身份去重；Chat 未明确用途时沿用整段提交显示。

整组折叠同时隐藏过程正文和工具，单工具详情保持独立，手动折叠不因新增正文解除。最终回答仍在组外，没有工具的过程组也可查看。

恢复使用同一身份和 Session/Turn 分组，取消、失败和中断不撤回已确认正文。

过程预览与最终候选分别合并，工具出现不撤回已明确的过程正文；重试删除本尝试未确认预览，失败/取消保留本次 Audit，迟到快照不复活。此通路不展示 reasoning，也不把预览写入 History。

[证据：过程回复分组与恢复](evidence/tui-conversation.md#过程回复分组与恢复)。

[证据：过程流式生命周期](evidence/tui-conversation.md#过程流式生命周期)。

#### 耗时展示

成功耗时使用独立灰色尾注，文案随[界面语言](internationalization.md)切换，只附到本 Turn 最后一条最终回答；恢复缺少值时省略，零值仍显示不足一秒，不改变正文。计时来源归 [agent-runtime AR-001](agent-runtime.md)。

[证据：成功耗时](evidence/tui-conversation.md#成功耗时)。

### CV-010: Managed conversations remain outside the workspace

在工程目录中，日常托管 TUI 可通过 `cargo cba <repository-path>` 启动；项目内 `.cargo/config.toml` 将其直接映射到 `cargo run -- --repo <repository-path>`，不改变 CLI 语义或系统环境。

生产执行预算来自实际选中的模型 profile，不存在统一的 1M/64K/800K 默认。`--debug-compact` 是仅作用于当前进程的验收开关，将窗口、输出预留与压缩阈值分别限制到原值与 64K/4K/50K 的较小者（`main::execution_limits_for_model`）；关闭方式是省略该参数，不读取或持久化环境状态。示例：`cargo cba <repository-path> --debug-compact`。

无参数启动规范化当前目录并显示空白 TUI；模型按显式profile→显式默认→最后有效工作选择恢复。无常驻顶部行；项目短名在输入框上方左侧，容量、模型名称与思考策略集中在右侧，不再提供F3完整身份入口。

会话目录位于平台应用数据目录并按 workspace 隔离；首个普通问题前不创建 Thread。

会话列表显示手动标题、自动生成标题或首条非空原始用户消息，附当前/不可恢复状态、会话ID及基于JSONL修改时间的最近活动时间；时间不可用时安全降级，不影响列表与恢复。

会话列表命令和新建命令只在本地处理；`/models`为日常模型/思考选择，`/configure`为SDK/Custom分类的Provider配置入口，细节由[模型服务能力](model-services.md)拥有；输入 `/` 时按前缀筛选候选，方向键选择且确认候选只填入命令。

切换销毁旧 Agent 后用新 Session 恢复目标 Thread；删除连续两次Ctrl+D确认；当前空闲会话允许删除，后台转保留模型的空白态、前台列表保持打开，选中候选不自动加载，运行中、工具取消后尚未退出或其他进程持锁时拒绝。

列表默认聚焦搜索，按标题和原始用户提问过滤，支持鼠标选择、删除后相邻落点及失败后重新确认；空白态重复/new不创建记录，/clear沿用/new。

Ctrl+R手动改名，Enter保存、Esc取消，空值恢复默认；元数据独立持久化，不改变事实、活动排序或后台会话。保存保持搜索和列表；失败保留草稿。

应用级TerminalHost跨空白态和Agent态保持终端，首次提交和内部切换不重入备用屏幕。完整交互规则归[界面契约](../contracts/INTERFACE_CONTRACT.md)。

首个成功回合后后台尝试一次自动标题，失败保留本地标题，手动决定优先；输入、调用与迟到结果边界归[界面契约](../contracts/INTERFACE_CONTRACT.md#managed-tui-conversation-shell)，[自动标题证据](evidence/tui-conversation.md#自动标题)保留回归入口。

[证据：托管会话与命令](evidence/tui-conversation.md#托管会话与命令)。

### CV-011: Queue/Steer client projection and serial delivery

队列增长只占用输入框上方的对话空间；模型信息始终贴住输入框，宽窗口分列、窄窗口或模型操作提示时分行，不悬浮遮盖正文。

[证据：队列布局](evidence/tui-conversation.md#队列布局)。

工作节点保留稳定身份和显示段归属；迟到工具结果及过程确认更新原节点，重试删除预览不改变后段身份。各段共享折叠，用户消息和最终回答始终在组外；当前采样的过程内容位于最终回答预览之前。实时和恢复按相同消息边界分段，旧日志不补造执行时序。

[证据：工作节点与显示段](evidence/tui-conversation.md#工作节点与显示段)。

空闲普通发送与 Queue 直接启动，用户消息立即显示为提交中，记录回执原位确认；托管首问创建前后保留同一输入身份。启动期间再次输入排到下一 Turn；启动失败在原消息标明未交付，支持 Ctrl+U 取回。

[证据：启动交付与回执](evidence/tui-conversation.md#启动交付与回执)。

正常 TUI 入口支持运行中编辑、Enter Steer、Tab Queue，待发内容在输入框上方独立显示，无待发项时不留空白，不进入正式对话；按提交身份消费记录回执，重复回执不重复展示，同文不同身份保留独立消息。

已提交回答不被后续预览覆盖；同 Turn 多条输入在实时和恢复中保持一个逻辑活动组，工作显示按用户输入和已提交回答分段，所有段共享折叠及终态。`pending_content_renders_by_composer_without_becoming_conversation` 同时验证待确认和 Queue 所在行位于输入框之外、上方。

客户端在 NoActiveTurn 后保留身份转串行 start，Mismatch 按 actual 最多重试一次，不可 Steer 则保留拒绝项。Queue 只在正常终态和允许提交时逐条启动不同 Turn；普通取消/失败按顺序恢复 Queue 到原草稿之前。实现位于 `tui/pending_inputs.rs`、`tui/steering.rs` 和 `tui.rs::run_loop`，证据位于 `steering_tests.rs`、`steering_integration_tests.rs`、`pending_inputs.rs` 单元测试及 `content_tests.rs` 的回执测试。

取消完成时，先处理记录回执，剩余多个未确认普通 Steer 按顺序换行合并成一次新提交，单条保留身份；客户端保留合并来源身份关联，成功后不留下原待确认项。Queue 不参与合并，初始 start 或拒绝项不自动重发，全部确认后不启动空 Turn。合并启动失败或再次取消后完整文本可用 Ctrl+U 恢复。

[证据：取消后合并重提](evidence/tui-conversation.md#取消后合并重提)。

规模性能可通过[性能基准指南](../guides/tui-performance.md)复跑。同宽追加或修改消息时，保留首个变化消息之前的布局、复制坐标和动画几何，只重建后缀；宽度、语言或选择快照失效仍按原规则全量重排，阅读锚点与复制内容不变。见[增量布局证据](evidence/tui-conversation.md#长历史增量布局)。这不是按需布局/虚拟化，冷恢复和宽度重排仍与完整历史规模有关，不替代真实终端体验。

### 弹窗关闭与取消

Esc优先返回/关闭当前页面、内部编辑/确认或候选；前台层全部关闭后再按Esc才取消Turn。事件确认同步前台状态，防止快速连续按键穿透；不修改其余快捷键或运行中命令分发。

### 对话用量显示

`/usage`的`本对话累计（主线程）`跨重启保留，最近请求采用样本保存的实际模型名称；切换同一Thread的模型或重建Session后从恢复快照继续。计量元数据独立于模型History和可见消息，压缩及翻页不重置。已有日志没有完整计量时显示历史不完整，首次新增计量后也不将旧请求当作零值。恢复与实时累计使用同一规则，事实与失败边界见[持久恢复契约](../contracts/PERSISTENCE_CONTRACT.md#请求用量持久化)。

## Impact Surface

| Change area | Recheck |
| --- | --- |
| Conversation、Markdown、滚动、过程组与预览 | CV-009、CV-011 |
| workspace 会话目录、删除、重命名及切换 | CV-010；durable-thread-recovery DTR-003/008/009 |
| 斜杠命令分发、路径文本、前导空格与未知命令反馈 | Scoped UI feedback；CV-010命令补全与别名测试 |
| 启动、Steer、Queue、取消、迟到回执与恢复草稿 | CV-011；agent-runtime AR-016 |
| 事件字段或 Trace 时机 | agent-runtime AR-005/007/012；观测契约 |
| 模型选择与接入弹窗 | model-services MS-003/005/008 |

## Verification limits and history

[具名回归定位](evidence/tui-conversation.md)说明自动化证据覆盖面；列出测试不表示已运行，字符网格和合成输入不替代真实终端体验。

执行批次、诊断演进和验收事实归[证据历史](../archive/2026-10-23-tui-capability-evidence-history.md)、[M0.5记录](../archive/2026-10-21-steer-delivery-and-experience.md)、[架构治理记录](../archive/2026-10-21-architecture-governance-delivery.md)和[会话收束记录](../archive/2026-10-16-conversation-and-model-closure.md)。当前工作与待确认项只由[STATUS](../STATUS.md)维护。
