# Codex CLI 渲染框架与活动记录闭环调研

本包保留已结束的P1–P5与SDK流式切片的设计和调研来源（traceback-only）。阶段证据见[收束记录](../2026-10-16-conversation-and-model-closure.md)，当前行为见[界面契约](../../contracts/INTERFACE_CONTRACT.md)。未采纳推荐仍是历史候选，不因归档变为接受或已实现；后续启动只看[STATUS](../../STATUS.md)。

调研日期：2026-10-15。用途：为 CodebaseAgent 对话体验讨论建立源码依据，不是实施方案。本文以调研固定的官方 main 为主，本地旧快照仅作对照；不涉及另一个线程的非功能重构。

## A1. 阅读导航、版本与核心结论

- 想先理解体验：读 A2、A5、A7。
- 想理解整体渲染框架：读 A3、A4。
- 想跟踪工具事件到屏幕：读 A5、A6。
- 想核对旧版差异和证据限制：读 A8、A9；附录 B 保留本地完整分析。

官方 main 固定为 **bb64b894fd67158be0f874872e6d7bfe717e7368**，通过 GitHub connector 按 ref 读取下述源码；永久链接均指向这个 SHA。它是调研时 main 的源码状态，不表示这些行为已经发布到用户安装的 CLI。早期读取可变 main 仅用于定位，本文主结论按固定 SHA 重新核对。本地仓库为 **477cbd9e21e395973b765243f56a8b3a1a2573ac**，没有更新、pull 或 reset。

**最新源码已经有真正可重新展开的活动折叠，而且改变了主界面的渲染所有权。** 当前默认配置倾向全屏保留式 transcript：程序拥有历史区域，可重新画此前的内容。旧式终端 scrollback 仍保留为另一模式。不能再用本地旧版的“Ctrl+T 另开记录页、主界面不能逐组展开”概括当前设计。

但它也不是用户设想的完整复刻：活动默认精简，用户可打开细节；已经手动打开的活动完成后保留展开；没有发现“整轮结束统一把所有思考及工具压成一个总折叠块”的状态机。

## A2. 当前主界面有哪些模式

| 维度 | 当前源码行为 | 直接影响 |
| --- | --- | --- |
| 屏幕所有权 | TranscriptMode::Owned / Terminal | 决定历史区域由应用重画，还是交给终端原生回滚 |
| 配置 | tui.fullscreen_transcript 缺省为 true | 正常条件下进入 Owned；终端不允许 alternate screen 时仍降级 |
| 切换配置 | save_fullscreen_transcript 写配置并提示重启 | 不在会话中途把终端历史强行换成另一套所有权 |
| 内容投影 | Rich / Raw | 格式化内容与原始文本投影，不等同于展开/折叠 |
| 详细程度 | compact / detailed | compact 可逐活动展开；detailed 展示详细记录并停用局部折叠控制 |
| 读取位置 | Latest / Reading(anchor) | 自动跟随最新输出，或停留在用户阅读位置 |
| 临时覆盖层 | transcript、列表、模态请求等 | 与主 Owned transcript 分开；输入优先级和光标归属需协调 |

证据：[core/src/config/mod.rs:4657](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/core/src/config/mod.rs#L4657)、[tui/src/transcript_mode.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_mode.rs)、[tui/src/app/tui_mode_picker.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/tui_mode_picker.rs)、[tui/src/transcript_view/disclosure.rs:165](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/disclosure.rs#L165)。因此“TUI 折叠后不能展开”不成立，能否展开取决于应用是否保留记录模型并管理可重绘的视口。

## A3. 整体渲染框架地图

```mermaid
flowchart TD
    S[CLI 启动 / 配置 / AppServerSession] --> A[App::run 主事件循环]
    E[服务器通知 / 当前线程缓冲事件] --> A
    I[TuiEvent 键盘 鼠标 粘贴 Draw] --> A
    T[流提交时钟 / 重连 / 定时状态] --> A
    A --> C[ChatWidget 业务事件与活动状态]
    C --> H[HistoryCell 类型与活动组]
    H --> Q[AppEvent InsertHistoryCell]
    Q --> R[App.transcript_cells]
    C --> L[尚未提交的 active cell / 流尾]
    R --> O{终端所有权}
    L --> O
    O -->|Owned| V[TranscriptView 历史与实时尾部]
    O -->|Terminal| N[native_history + inline 动态区]
    V --> P[可见行布局 + 选择/搜索/展开状态]
    P --> F[全屏 transcript + composer + overlay]
    N --> F
    F --> B[ratatui Buffer / 自定义 Terminal]
    B --> X[CrosstermBackend / stdout / 终端]
```

这是一套“事件更新业务状态，类型提供显示投影，视口管理阅读状态，终端后端提交画面”的分工。活动折叠不是命令执行层的工作，也不靠从已经打印的文本中反向解析命令。

| 层 | 关键对象/文件 | 职责 |
| --- | --- | --- |
| 启动与循环 | App::run，app/startup.rs | 建立 AppServerSession；select 同时处理应用事件、当前线程、终端、服务器、流提交节拍、重连 |
| 终端会话 | Tui，tui.rs | raw/alternate screen、mouse capture、终端恢复、frame requester、同步刷新 |
| 应用协调 | App，app.rs | 会话与历史列表、overlay、输入路由、Owned/Terminal 选择 |
| 对话业务 | ChatWidget，chatwidget/* | 事件转活动状态、流式回答、工具状态、底部输入状态 |
| 历史单元 | dyn HistoryCell，history_cell/*，ExecCell | 显示文本、原始文本、详细文本、compact、activity IDs、可展开信息 |
| 保留式阅读器 | TranscriptView 及子模块 | 布局缓存、可见行、滚动锚点、选择、搜索、局部展开、copy/select mode |
| 组合画面 | app/owned_transcript.rs | transcript 与 composer 分区，叠加对话框，设置光标和调度重绘 |
| 旧式历史输出 | app/native_history 与 history_ui | 维护终端原生回滚对应的已输出/待输出状态 |
| 文本与后端 | transcript_view/text、render、Markdown、custom terminal | Unicode/换行/源偏移映射、样式、Buffer 与终端输出 |

主要入口：[tui/src/app/startup.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/startup.rs)、[tui/src/app.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app.rs)、[tui/src/tui.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/tui.rs)、[tui/src/app/owned_transcript.rs:79](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/owned_transcript.rs#L79)。

## A4. 一帧如何画、如何避免跳动

Owned 的 render_owned_transcript 先同步历史投影、live tail、活动成员 ID、搜索状态，再把屏幕切为 transcript 与底部 composer。composer 有高度边界；补全建议和模态覆盖层在其后绘制，前景交互拥有最终光标。应用先清理目标画面，然后按当前状态重画。它不是每来一个 token 就无条件重新排版全部历史。[tui/src/app/owned_transcript.rs:112](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/owned_transcript.rs#L112)

HistoryCell 的 compact_hyperlink_lines、expanded_hyperlink_lines、transcript_hyperlink_lines 分别提供精简、局部展开和详细记录内容。activity_ids 给视图稳定身份；activity_disclosure 告诉它还隐藏了多少信息。默认 expanded_hyperlink_lines 复用详细记录投影；具体类型可覆盖。[tui/src/history_cell/mod.rs:238](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/history_cell/mod.rs#L238)

布局缓存按宽度、单元身份、投影、展开状态、动画节拍等决定是否复用；稳定单元可缓存，可变外部状态单元需重新测量。缓存限制为 64 个条目、约 8 MiB，允许单个超大条目。折叠状态只格式化必要的精简内容，未打开的完整工具输出不会被无条件全部物化。[tui/src/transcript_view/layout.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/layout.rs)

滚动位置不是单纯“第 N 行”：Reading 使用单元键、源文本 offset 和 row bias。resize 导致换行变化时仍能按源位置定位。用户开始阅读/选择时可持有画面版本，后台活动继续更新也不强行把当前段落替换掉；回到 Latest 才恢复跟随。新活动提示与真正画到最新行关联，而非任何服务器事件都清除提示。[tui/src/transcript_view.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view.rs)、[tui/src/transcript_view/mutations_tests.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/mutations_tests.rs)

Draw 来自 frame requester；可见运行态动画会安排下一帧，流文本还受提交节拍影响。终端层同步输出一次画面，Owned 在第一次实际绘制时进入 alternate screen，尽量避免先切屏再闪烁。Terminal 分支仍采用动态 inline 区与原生历史，不应套用 Owned 的任意历史行重画假设。[tui/src/tui.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/tui.rs)、[tui/src/app/history_ui.rs:25](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/history_ui.rs#L25)

输入按模态/特殊模式、transcript、composer 等归属协调。鼠标先用当前布局判定命中，composer 区域先处理；transcript 还区分点击链接、拖选、滚轮、活动控制按钮。纯复制或选择允许的条件与提交/编辑输入不同，不能靠全局吞掉所有按键实现折叠。[tui/src/app/owned_transcript.rs:388](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/owned_transcript.rs#L388)、[tui/src/transcript_view/input.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/input.rs)

## A5. 活动记录完整闭环

### A5.1 事件、模型、预览与完成

命令开始建立 ExecCall，保存 call_id、解析后的命令、开始时钟和 source；输出 delta 按 call_id 追加预览；完成事件以最终 aggregated_output 替换实时预览并记录 exit_code、duration。完成匹配失败不能悄悄附着到无关活动。ChatWidget 维护活动尾部，flush 时通过 InsertHistoryCell 交给 App 保留。[tui/src/chatwidget/command_lifecycle.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/chatwidget/command_lifecycle.rs)、[tui/src/exec_cell/model.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/exec_cell/model.rs)

Owned 下提交历史只是将 `Arc<dyn HistoryCell>` 放进 transcript_cells 并请求刷新，**不把每个已完成活动不可逆地写进原生 scrollback**。这正是随后能对过去活动展开/收起的基础。[tui/src/app/history_ui.rs:25](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/history_ui.rs#L25)

普通命令 compact 显示标题和最多 3 行输出尾部；运行中使用活动指示，成功为绿色圆点，失败为红色圆点并显示 Failed (exit N)。有隐藏输出或命令详情时提供展开入口，短到没有隐藏详情的命令不必出现按钮。UserShell 保持其不同的较长预览规则。[tui/src/exec_cell/compact.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/exec_cell/compact.rs)、[tui/src/history_cell/activity_preview.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/history_cell/activity_preview.rs)、[tui/src/exec_cell/render.rs:222](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/exec_cell/render.rs#L222)

### A5.2 哪些内容组成一组

新版 ExecCell 内部为 `ActivityGroup<ExecCall>`，其 calls 顺序固定；details 保存“出现在第几个调用之后”的详情，便于在展开时恢复正确时序。探索型 read/list/search 相邻时可合并；普通任意成功命令不再沿用本地的通用 Ran N commands 合并规则。探索组即使一个调用失败，也可继续接纳后续相邻探索；精简标题追加红色失败数。[tui/src/exec_cell/model.rs:82](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/exec_cell/model.rs#L82)、[tui/src/exec_cell/render.rs:237](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/exec_cell/render.rs#L237)、[tui/src/history_cell/activity_group.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/history_cell/activity_group.rs)

隐藏 ReasoningSummaryCell 和 UnifiedExecInteractionCell 可进入兼容的探索/电脑活动组；可见的普通回答、其他不兼容活动不能随意吞进组。详情保留原位置，prepend 较早历史时同步平移位置，不重建正在运行的时钟或丢失输入。[tui/src/chatwidget/activity_groups.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/chatwidget/activity_groups.rs)、[tui/src/history_cell/activity_details.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/history_cell/activity_details.rs)

这里的组不是整轮万能容器。命令、电脑活动、MCP、搜索等具体类型仍有各自生命周期与投影；不能将“存在活动抽象”解读为“所有工具必然合并到同一个组”。

### A5.3 默认折叠、手动展开、完成后状态

```mermaid
flowchart LR
    E[新活动 IDs] --> C[默认 compact]
    C -->|点击控制 / F4后确认或右键| X[expanded IDs集合]
    X -->|左键或再次确认/点击| C
    C -->|完成| HC[历史 compact]
    X -->|完成并提交| HX[历史仍 expanded]
    HC -->|手动展开| HX
    HX -->|手动收起| HC
```

图中的左/右键指键盘方向键；鼠标点击的是活动控制行。DisclosureState.expanded 默认空。用户切换时把活动的稳定成员 ID 加入/移出集合；成员以 exec:call_id 等命名，避免不同类型冲突。live 活动提交到历史、相邻组增长、历史页面合并时，使用成员身份找回对应对象。**用户打开过的活动完成后仍可保持展开，不是结束就强制关闭。** [tui/src/transcript_view/disclosure.rs:18](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/disclosure.rs#L18)、[tui/src/transcript_view/disclosure.rs:51](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/disclosure.rs#L51)

compact rich 下可鼠标点击 “+ N lines / + Show details / − Show less” 控制行。默认 F4 聚焦活动；确认键切换，左收起、右展开，上下导航活动，Home/End 到边界，取消退出活动焦点；普通文本输入让出焦点。详细模式或 Raw 不处理局部 disclosure。这些控制行不混入复制的原始源文本。[tui/src/keymap.rs:1674](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/keymap.rs#L1674)、[tui/src/transcript_view/disclosure.rs:136](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/disclosure.rs#L136)、[tui/src/transcript_view/layout.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/layout.rs)

切换折叠会使相应布局和 live key 失效。仍是同一单元时保留阅读位置；重新分组导致对象变化时改用稳定成员和组头定位。搜索可以临时展开匹配内容，所以“因搜索看到了细节”也不能直接当成用户永久展开状态。[tui/src/transcript_view/disclosure.rs:315](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/disclosure.rs#L315)

## A6. 思考、最终回答、回放和异常

新版 reasoning factory 明确用 transcript_only=true 创建摘要块。它与本地“按标题是否存在决定主视图展示”的旧分支不同。兼容活动组吸收这些隐藏摘要后，展开时按原位置显示；没有兼容组也仍是独立详细记录单元。这里分析的是协议提供的 reasoning summary 显示，不意味着读取了模型全部内部推理。[tui/src/history_cell/messages.rs:750](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/history_cell/messages.rs#L750)、[tui/src/chatwidget/activity_groups.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/chatwidget/activity_groups.rs)

回答仍经过 ChatWidget 流式控制和历史单元提交。最终内容不是 ActivityGroup 中一个被统一收起的子节点；本文核对的 disclosure 只管理活动成员 ID，不管理整个 turn 的统一展开状态。思考不在 compact 主记录中显示，和“先展示所有思考，然后结束自动折成一块”是不同体验。[tui/src/chatwidget/streaming.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/chatwidget/streaming.rs)、[tui/src/chatwidget.rs:1203](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/chatwidget.rs#L1203)

| 场景 | 状态变化 | 用户最终看到什么 |
| --- | --- | --- |
| 普通命令持续输出 | live_output 更新，compact 只取尾部 | 指示动画、标题、短输出；可打开已有细节 |
| 命令成功 | duration 与最终输出写入，提交历史 | 绿色点、Ran；若已展开则仍展开 |
| 命令失败 | 非零 exit，最终输出保留 | 红点和错误码；展开查看更多输出 |
| 探索中一项失败 | 同组保留，可继续接新探索 | compact 标题显式失败数，详情恢复逐项内容 |
| 同组多个调用重叠 | call_id 更新对应成员，不按完成顺序重排 | 稳定调用顺序，已结束与运行中状态共存 |
| 中断 | streaming 中的中断处理结束活动；ExecCell.mark_failed 给未完成调用失败终态 | 不再假装仍运行；具体中断文案由业务路径提供 |
| 展开正在运行的组后完成 | 成员身份持续，live 锚点移入历史 | 原组保持可阅读，不跳到下一个无关活动 |
| 用户向上阅读时后台有更新 | Reading/held snapshot 保持，unseen 状态更新 | 当前阅读位置稳定，可主动回最新 |
| resize/主题变化 | 宽度/样式使布局失效 | 重新换行，按源锚点尽量保持位置 |
| 加载更早历史 | App 负责请求/分页，组跨页可重新合并 | 不把传输分页误显示为逻辑分组边界 |
| Raw 或详细模式 | 投影切换并清理相关布局/选择状态 | 内容展示规则改变，局部折叠按钮不参与 |

异常与并发证据：[tui/src/exec_cell/model.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/exec_cell/model.rs)、[tui/src/chatwidget/streaming.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/chatwidget/streaming.rs)。阅读与回放证据：[tui/src/transcript_view.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view.rs)、[tui/src/app/owned_transcript.rs:696](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/owned_transcript.rs#L696)。

分页补齐时 app/activity_groups 会检查真实的同 turn、相邻关系，合并旧/新探索或电脑活动，同时通知 native_history、TranscriptView、overlay 更新对象引用。正在运行的探索组还可吸收之前缺失的历史，保留运行时钟与 pending output。稳定成员 ID 解决“同一活动在不同页面/对象里仍是同一活动”，并不表示展开偏好已写入服务器持久存储；本次未找到跨进程恢复展开偏好的证据。[tui/src/app/activity_groups.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/activity_groups.rs)

## A7. 对用户最初疑问的直接回答

1. **适合 TUI，也能再展开。** 新版 Codex 选择拥有整个历史视口，鼠标与键盘都能操作。
2. **不是所有 CLI 都只能不断往下打印。** Codex 本身同时保留全屏 Owned 与终端 scrollback 两条路，后者才更接近原先看到的输出模式。
3. **源码中有颜色状态点、精简工具预览和活动展开，但不等于完全照搬 Codex App。** 默认精简、用户按需看细节，是已实现事实；“运行全展开、每个调用结束自动关闭、最后整轮再折叠”不是这里的完整规则。
4. **真正的工程成本在历史所有权。** 一旦应用负责重画历史，也要承担滚动锚点、复制选择、搜索、鼠标命中、resize、后台更新与分页合并。不能只加一个 expanded 布尔变量就认为体验完成。

以上是源码事实及其直接解释，不在本轮选择 CodebaseAgent 的实现方案。

## A8. 新旧版本对照，防止混读

| 项目 | 本地 477cbd9 | 官方 main bb64b894 |
| --- | --- | --- |
| 主渲染 | inline + 原生 scrollback | Owned 全屏默认倾向，另保留 Terminal |
| 历史细节 | Ctrl+T 独立 overlay | 主保留式视图有 compact/detailed 与逐活动 disclosure |
| 逐活动展开 | 没有对应状态/入口 | expanded ID 集、F4 聚焦、键鼠控制 |
| 活动模型 | ExecCell.calls | ActivityGroup.calls + 有序 details |
| 命令合并 | 普通成功命令可精简成 Ran N | ExecCell 合并以探索兼容性为界 |
| 探索失败 | 旧版失败结束策略 | 探索组可继续开放，compact 显示失败数量 |
| reasoning factory | 是否 transcript-only 按文本标题形态分支 | new_reasoning_summary_block 明确 true |
| 历史分页 | 旧回放/overlay 投影 | 补充跨页组恢复及 retained 阅读快照 |
| 已展开后完成 | 无此状态 | 保留展开与阅读身份 |

附录 B 的行号与结论只属于本地 SHA，尤其不能把其 Ctrl+T、32 项普通成功命令组、reasoning 标题分支混进 main 调用链。

## A9. 已有测试、验证范围与缺口

本次静态读取测试正文，没有执行测试、编译或启动模型。可作为回归意图的证据：

- [tui/src/transcript_view/layout_tests.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/layout_tests.rs)：宽度、动画、可变帧失效，以及缓存复用/淘汰。
- [tui/src/transcript_view/mutations_tests.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/mutations_tests.rs)：跨页合并时保持阅读/选择，旧页吸收保留 live 阅读快照，区分历史补齐与真实新活动。
- [tui/src/transcript_view/input_tests.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/input_tests.rs)：滚轮速度与小数累积、拖选与链接点击互斥、命中区滚动后刷新。
- [tui/src/app/owned_transcript_tests.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/app/owned_transcript_tests.rs)：详细视图保持 composer 光标与屏幕；搜索/选择优先于 composer；模态与滚动区域；旧页加载不移动内容与光标；live 细节更新后再搜索。
- [tui/src/exec_cell/render.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/exec_cell/render.rs)：长输出裁剪、流预览、截断标记、宽行/URL 换行、禁用动画后稳定显示。

覆盖到 TUI 主循环、终端所有权、业务活动模型、活动精简/展开、布局缓存、键鼠路由、流输出、历史提交、reasoning、最终回复关系、并发/错误/中断、分页恢复与阅读稳定性。不是全仓所有辅助界面逐个像素审计，也不是 Codex App 代码分析。

限制：未做实际终端录屏或键鼠体验，不保证所有终端模拟器实际显示一致；未证明源码行为已发布；工具输出自身可能已被后端或 live storage 截断，“展开”只能恢复保留的数据；未确认跨进程保存展开偏好。通俗体验判断应结合另一份 CLI 比较报告，实施前再决定是否需要真机验证。

---

## 附录 B：本地 477cbd9 完整独立分析

以下保留最初本地调查作为版本对照。所有“本地”“当前文件”均限定 477cbd9；不是当前上游 main 的描述。

调研日期：2026-10-15。用途：为 CodebaseAgent 对话体验讨论建立源码依据；不是实施方案，也不改变现有学习或重构切片。

## 1. 阅读导航与证据边界

- 只想判断交互是否符合预期：读第 2、5、7 节。
- 想理解整个 TUI 如何画出来：读第 3、4 节。
- 想追踪一个工具调用从事件到屏幕：读第 5、8 节。
- 想核对回放、异常和验证证据：读第 6、8、9 节。

源码根目录是本地只读仓库 D:/Program/codex；HEAD 为 **477cbd9e21e395973b765243f56a8b3a1a2573ac**，提交时间 2026-10-14T15:55:56+08:00，提交说明为 docs(learning): add permission enforcement backend reference。开始与结束调查时 git status --short 均为空。本报告的文件位置均相对该仓库，以下表格中缩写 T/ 代表 codex-rs/tui/src/。行号针对本地快照。

已先读仓库规则和 CodeGraph，再读当前文件正文及相关测试。分析覆盖 TUI 渲染框架和活动记录端到端链路，没有编译、运行 CLI、调用模型或修改 Codex 源码。测试名称和断言是静态证据，不代表本次运行通过。代码中现有注释与实际分支不一致时，以实际分支为准，并明确说明。

**版本边界非常重要：本地没有此前聊天提到的“聚焦活动组后原地展开/折叠”实现。** 本地实现是成功命令的精简合并，以及 Ctrl+T 独立 transcript 记录页。另一个并行调研负责当前上游及其他 CLI 对比；不能把上游 main 的新实现套入这份本地调用图。本报告也不等同于 Codex App 实现说明。

## 2. 本地实际体验结论

本地 Codex CLI 确实会减少过程信息，但它采用的是几种不同机制：

| 机制 | 用户看见什么 | 能否原地展开 |
| --- | --- | --- |
| 活动 ExecCell 重绘 | 运行中显示 Running/Exploring，完成后更新状态；连续成功命令逐步变成 Ran N commands | 本地没有逐组展开状态或入口 |
| 输出预览限长 | 主视图保留少量输出，附提示去 transcript | Ctrl+T 进入另一页查看该单元的详细投影 |
| reasoning 显示策略 | 流中取标题做状态，完成后根据文本形态决定是否主视图显示正文 | 不是一个用户可折叠的“思考卡片” |
| 最终回答分隔 | 工具之后的回答开始流式输出，前面可插分隔线 | 不会把整轮过程统一收成一条 |
| transcript overlay | 单独铺满屏幕，能翻页，并持续接收尚未结束的活动 | 关闭后回到主视图，不是修改原记录的 expanded 属性 |

因此，“完成后收起一些工具内容”在本地成立；“每个工具完成自动折叠，整轮完成把所有思考再折叠，按组点开”不成立。主视图、详细记录页、原始输出模式是三个投影，不是同一张卡片的三个动画阶段。

关键证据（本附录固定版本的源码定位，不随现行目录迁移）：`codex-rs/tui/src/exec_cell/render.rs:186` 的 ExecCell 显示分支、`codex-rs/tui/src/app_backtrack.rs:218` 的打开记录页、`codex-rs/tui/src/chatwidget/streaming.rs:451` 的最终回答流入口。行号仅属于该历史版本，不作为当前机器文件链接。

## 3. 整体渲染框架地图

### 3.1 从终端入口到画面

~~~mermaid
flowchart TD
    Entry[run_main / run_ratatui_app] --> Bootstrap[配置与 app-server 会话启动]
    Bootstrap --> Run[App::run 主事件循环]
    Input[Crossterm 键盘/粘贴/窗口/焦点] --> Broker[TuiEventStream]
    Scheduler[FrameRequester 合并重绘请求] --> Broker
    Broker --> Run
    Server[AppServerSession 通知与请求] --> Run
    Run --> Route[线程路由 / 活动线程事件]
    Route --> Chat[ChatWidget 状态与生命周期处理]
    Chat --> Internal[AppEvent 内部事件]
    Internal --> Run
    Run --> Draw[App::handle_tui_event]
    Draw --> Main[主视图 ChatWidget + BottomPane]
    Draw --> Overlay[TranscriptOverlay / PagerView]
    Main --> Buffer[Ratatui Buffer]
    Overlay --> Buffer
    Buffer --> Terminal[custom_terminal 差分绘制]
    Terminal --> Output[Crossterm / ANSI / stdout]
~~~

入口并不直接消费模型 token 然后打印。TUI 是 app-server 客户端；它将服务端通知转换为显示状态，再由独立调度产生 Draw。嵌入式 app-server、本地 daemon、远程 app-server 的连接入口在 lib.rs 中；这几种连接方式可以共用后面的渲染体系。

| 层级 | 主要所有者与入口 | 解决的问题 |
| --- | --- | --- |
| 启动装配 | T/lib.rs:938 run_main、965 run_ratatui_app；T/app/startup.rs:82 App::run | 配置、终端初始化、恢复/新建会话、连接后端、退出清理 |
| 主事件循环 | T/app/startup.rs:713 | select 同时处理内部 AppEvent、活动线程事件、终端事件、app-server 事件、流式提交 tick 和标题定时刷新 |
| 服务端路由 | T/app/app_server_events.rs:57；T/app/thread_routing.rs:1771 | 区分全局与线程通知，保存非当前线程事实，把当前线程事件交给 ChatWidget |
| 当前会话状态 | T/chatwidget.rs；T/chatwidget/protocol.rs:4 | 把 Turn/Item/Delta 转为工具、思考、回答、输入和状态栏状态 |
| 历史展示模型 | T/history_cell/mod.rs:184 HistoryCell；T/chatwidget/transcript.rs:29 | 保存可重新投影的显示单元，而非只保留最终终端行 |
| 当前布局 | T/chatwidget/rendering.rs:10；T/render/renderable.rs:16 | 计算高度、分配区域、渲染活动尾部和输入区 |
| 底部交互 | T/bottom_pane/mod.rs:1 | composer 与模态 view 栈；决定局部焦点和按键消费 |
| 历史记录页 | T/pager_overlay.rs:464 | 历史单元、实时尾部、分页、滚动、缓存 |
| 重绘调度 | T/tui/frame_requester.rs:31 | 合并立即/延迟请求，避免每个事件都直接刷终端 |
| 终端绘制 | T/tui.rs:973；T/custom_terminal.rs:409 | 视口增长、历史插入、同步更新、Buffer 差分、光标样式及位置 |
| 终端兼容 | T/tui/scrollback.rs:18；T/insert_history.rs | 普通终端、Zellij、Windows Terminal 的滚动与换行策略 |

这些职责拆分有直接原因：后端事件快慢不等于合适的刷新频率；保存事实不等于立刻写入不可编辑的终端 scrollback；详情页也不能只复用已经截短的屏幕文字。

### 3.2 主视图不是“每帧重画全部聊天历史”

主视图由两部分协作：

1. 已提交历史：App.transcript_cells 保存 `Arc<dyn HistoryCell>`，同时把该单元的主视图行写入终端原生 scrollback。
2. 当前可变区域：ChatWidget.transcript.active_cell 保存尚可变化的单元；加上活动 hook、部分待插入提示、BottomPane 组成当前动态视口。

工具成功后仍可暂留 active_cell，即使它已经没有运行中的调用。这样下一次兼容调用可以并入同一组，并把这一块重新画成摘要。flush_active_cell 才通过 AppEvent::InsertHistoryCell 将它提交给 App。这里的“active”是可变显示槽，并不等于一定有任务在执行。

App::insert_history_cell 同时更新结构化历史和已打开的 transcript；overlay 占用屏幕期间，主视图要插的行进入 deferred_history_lines，关闭 overlay 后再回填。见 T/chatwidget.rs:1226、T/app/history_ui.rs:24、T/app/resize_reflow.rs:104、T/app_backtrack.rs:233。

### 3.3 视口、布局、字体宽度与文本样式

Renderable 提供 render、desired_height、可选 render_scrolled 和光标接口。ChatWidget::as_renderable 用 FlexRenderable 组合活动单元、hook、提示、底部输入区域；底部面板优先保留空间，活动内容超出可用高度时显示底部，防止长工具输出挤掉输入区。

HistoryCell 产生逻辑 Line/Span，并能按宽度报告换行后的高度。adaptive_wrap、Paragraph、HyperlinkParagraph 共同处理换行和终端超链接。Markdown 源码由 markdown_render、streaming/render 等生成带样式的行；Bash、代码块和 diff 使用 render/highlight、diff_render。终端输出最终仍是字符单元 Buffer，不是 HTML DOM。

活动单元高度缓存的 key 含单元身份、revision、宽度、render_mode、语法主题 revision；内容变化 bump_active_cell_revision，宽度变化自然失效。不能只缓存“字符串行数”，因为长 URL、宽字符和实际终端换行会影响占用行数。见 T/chatwidget/transcript.rs:9、T/chatwidget/rendering.rs:113、T/history_cell/mod.rs:175。

### 3.4 重绘与光标闭环

状态处理 request_redraw / schedule_frame → FrameScheduler 合并请求 → broadcast Draw → TuiEventStream → App::handle_tui_event → pre_draw_tick 与尺寸处理 → render_chat_widget_frame → Tui::draw / draw_with_resize_reflow → custom_terminal::try_draw_with_size。

FrameScheduler 上限为 120 FPS，表示限频，不表示一直以该频率绘制。动画另按自身需要安排下一帧；transcript 滚离底部时不为看不见的活动尾部持续安排动画帧。终端先 flush 新旧 Buffer 差异，再设置光标，最后交换 Buffer；Tui 通过 synchronized update 将历史插入和当前视口绘制放在同一次更新中，降低闪烁。

证据：T/tui/frame_requester.rs:96、T/tui/frame_rate_limiter.rs:13、T/app.rs:784、913、T/tui.rs:992、T/custom_terminal.rs:409、T/app_backtrack.rs:376。

## 4. 模式、输入与记录页

### 4.1 三种内容投影与终端屏幕模式是不同维度

| 维度 | 实现 | 行为 |
| --- | --- | --- |
| Rich 主历史 | HistoryCell::display_lines / display_hyperlink_lines | 精简工具输出、命令汇总、Markdown 样式 |
| Raw 主历史 | HistoryRenderMode::Raw → raw_lines | 面向复制的纯文本；Alt+R 默认切换并触发历史重排；不自动等价于“所有 reasoning 可见” |
| Transcript | transcript_lines / transcript_hyperlink_lines | 单元专门定义的详细形式；Exec 展开所有调用，但其他单元可能仍有截断/转换 |
| 正常交互屏幕 | inline 视口 + 原生 scrollback | 保持 shell/终端滚动体验 |
| 记录页屏幕 | open_transcript_overlay → enter_alt_screen | 默认允许 alternate screen 时暂用另一屏；关闭恢复之前视口 |
| 禁用 alternate screen | --no-alt-screen 或 tui.alternate_screen=never | enter/leave_alt_screen 直接返回；仍可进入 overlay 逻辑，但没有独立备用屏的保护与恢复效果 |

lib.rs:1804 的 auto/always 是“允许使用备用屏”，不代表普通聊天主界面从头到尾都运行在全屏备用缓冲区。真正进入备用屏的是对应 overlay 等调用路径。ScrollbackStrategy::FullScreen 也只是历史插入兼容策略，不能把这个名字解释成第三种产品页面。

### 4.2 本地没有逐活动节点焦点

主视图输入经过 App 快捷键、ChatWidget、BottomPane 局部视图/composer 分层路由。弹窗拥有局部焦点时，顶层快捷键会受限制。没有发现本地活动组的 expanded 集合、节点选择器或“向左折叠、向右展开”路径。

默认 Ctrl+T 开记录页；页内 ↑/↓ 或 k/j 逐行滚动，PageUp/PageDown 翻页，Ctrl+U/D 半页，Home/End 跳首尾；q、Ctrl+C 或 Ctrl+T 关闭。键位可配置。Esc/Enter 还涉及 backtrack 用户消息选择，不应当作工具折叠快捷键。

直接鼠标事件在 TuiEventStream 被忽略，因此本地没有点击工具标题展开。进入备用屏时 EnableAlternateScroll 允许某些终端把滚轮转换为方向键；这是滚动兼容，不是节点点击支持。见 T/keymap.rs:1401、1608，T/app/input.rs:350，T/tui/event_stream.rs:250，T/tui.rs:831。

### 4.3 记录页保持实时与阅读位置

TranscriptOverlay 持有已提交单元；每次 Draw，App 从 ChatWidget 提取 ActiveCellTranscriptKey 和当前活动单元的 transcript 行，作为只读 live tail 追加。key 包含 revision、宽度、动画 tick 等，避免状态变化后详情页冻结。实时尾部还可合并活动 hook、usage 等异步单元；尚未完成的 reasoning_buffer 不在该尾部投影内，因此不能承诺 Ctrl+T 会实时逐字显示正在生成的思考正文。

如果用户原本在底部，新内容继续跟随底部；用户已经上翻，则保持手动位置。单元完成转入历史时替换实时尾部，避免同时保留两份。同一回答的流式片段被合并时，也同步更新 overlay 的索引和高亮。见 T/pager_overlay.rs:599、764、T/app_backtrack.rs:376。

## 5. 活动记录核心闭环

### 5.1 一个命令从开始到完成

~~~mermaid
sequenceDiagram
    participant S as AppServerSession
    participant A as App/线程路由
    participant C as ChatWidget
    participant E as ExecCell
    participant H as App历史与终端
    S->>A: ItemStarted(CommandExecution)
    A->>C: handle_server_notification
    C->>C: 结束先前回答流 / 必要时FIFO延期
    C->>E: add_call 或新建 active_cell
    C->>H: request_redraw
    S->>A: CommandExecutionOutputDelta(item_id)
    A->>C: on_exec_command_output_delta
    C->>E: 按call_id追加LiveCommandOutput
    C->>H: bump revision + redraw
    S->>A: ItemCompleted(CommandExecution)
    A->>C: on_command_execution_completed
    C->>E: complete_call(exit_code,完整结果,duration)
    alt 可继续成功合组
      C->>H: 留在active_cell，重画精简摘要
    else 需要结束此单元
      C->>H: InsertHistoryCell
      H->>H: 保存HistoryCell + 插主视图行
    end
~~~

主要入口：T/chatwidget/protocol.rs:72、94；T/chatwidget/command_lifecycle.rs:21、55、243、322；T/exec_cell/model.rs:91、153、236。

running_commands 负责命令开始信息；ExecCell.calls 保存组内 call_id、command、解析后的 Read/List/Search 类别、来源、输出、时长。输出 delta 只追加到匹配的当前 ExecCell；完成事件带的 aggregated_output 替换流中预览，不把两者简单相加，因此不会重复输出。

完成状态不是只看 exit_code：服务端 status 不是 Completed 时，映射强制成为非零失败码；服务端 Completed 且省略 exit_code 时按默认 0 处理。UI 没有额外“取消命令”颜色枚举；回合取消会在活动单元上走失败收尾。

### 5.2 命令合组规则，不能简化成“每个工具结束就折叠”

- 只读 Read/ListFiles/Search 命令可以构成 Exploring 组；重复连续读取文件名可以去重合并。
- Agent、UnifiedExecStartup 来源的连续成功调用可以留在同一 ExecCell；UserShell 不属于可精简来源。
- 多调用组只有在“非纯探索组”或“组已不再运行”时使用 compact_group_display_lines；仍在运行的纯探索组展示 Exploring/Read/Search 等语义行。
- 精简行只统计从组开头连续成功完成的前缀。后面有运行、失败或不适合精简的调用，继续逐条显示；不会把失败吞进绿色 N commands。
- 达到 32 条且组内没有运行调用才 flush；并发运行的探索组可以暂时超过 32，等待全部结束再提交。32 是已完成组边界，不是并发调用硬上限。
- 一条独立成功普通命令仍按 Ran command 显示；并入后续调用后才可能出现 Ran 1 command 摘要。单条探索命令完成可以是 Explored，不保证每条都会立刻只剩标题。
- 新的非兼容内容、回答流、用户注意力请求、Turn 完成等会结束已完成组。reasoning 的 transcript-only 条目也可能触发完成组 flush，避免详情页顺序混乱。

依据：T/exec_cell/model.rs:91、168、251；T/exec_cell/render.rs:186、249、293；T/chatwidget.rs:1234、1250；T/chatwidget/tests/exec_flow.rs:5、365、397。

### 5.3 状态点和输出量

普通命令与 MCP：运行使用动画指示或静态点；成功绿色粗体点，失败红色粗体点。Exec transcript 为每条命令显示 $ 命令、输出以及绿色 ✓ 或红色 ✗、退出码和耗时。Exploring 是组级活动指示，不能推导为每个内部调用都拥有独立彩点。

普通命令主视图逻辑输出预览上限 5 行，UserShell 为 50 行；渲染还会按实际屏幕行限长，避免一个超长行撑满界面。省略提示指向 Ctrl+T。流输出缓存超过 1 MiB 后保留有界的头尾片段，并显式显示省略；即使 transcript 更详细，也不承诺拿回已在存储层丢弃的字节。

依据：T/exec_cell/render.rs:33、197、397、473；T/exec_cell/live_output.rs:5、32、142。

### 5.4 MCP、搜索、文件改动等不是同一个命令组

| 类型 | 活动到完成的显示逻辑 | 边界 |
| --- | --- | --- |
| MCP | 创建 McpToolCallCell；匹配 call_id 完成并 flush；有图片可追加独立图片占位单元 | 未见 MCP 通用合组；Node REPL 有基于 title 的精简显示，不能外推给所有 MCP |
| Web search | 新建活动搜索单元；完成更新 query/action，再提交 | 未匹配当前搜索时单独生成完成记录 |
| 文件改动 | 开始生成 Edited/diff；失败追加失败块 | 不是等待完成后统一生成可折叠调用卡 |
| 图片工具 | 开始恢复工作状态，结束生成对应图片/路径记录 | 不是所有图片过程都有同形活动单元 |
| 协作 agent | 工具/子 agent 通知转换为对应历史行，概览另外维护线程状态 | 不把子 agent 每个内部调用自动当作父对话内的嵌套活动树 |
| Hook | 独立 active_hook_cell，具有自己的可见性和时序规则 | 不是 ExecCell.calls 的成员 |

依据：T/chatwidget/tool_lifecycle.rs:10、55、71、111、167、193；T/history_cell/mcp.rs:131、276；T/chatwidget/rendering.rs:47。不同类型有不同详情投影；普通 MCP 的错误文本在 transcript 分支仍可能截断，Node REPL 特化有更完整详情。这里“详细记录”不是完整原始协议日志。

## 6. 思考、回答和流式文本

### 6.1 reasoning 不能只看注释

ReasoningSummaryTextDelta 累积到 reasoning_buffer，从首个 **加粗片段** 提取状态标题；此时不会逐 token 把 reasoning 正文写进主历史。统一执行等待状态的优先级高于 reasoning 标题。ReasoningTextDelta 只有 show_raw_agent_reasoning 开启才进入相同处理。

完成时 on_agent_reasoning_final 创建 ReasoningSummaryCell。虽然此函数注释写着 transcript-only，但实际工厂的规则为：transcript_only = header.is_empty() && !title_only。

| 输入形态 | 完成后的主视图 | transcript |
| --- | --- | --- |
| 普通无标题正文 | 隐藏 | 可见正文 |
| **标题** 后换行再跟正文 | 可见正文，标题已分离 | 可见正文 |
| 只有 **标题** | 可见标题 | 可见标题 |
| 特定空 HTML comment 占位 | 过滤空部分 | 不伪造正文 |

所以既不是“一律显示完整思考”，也不是“一律隐藏到记录页”。更没有本地整轮 reasoning expanded 状态。这里处理的是服务端实际提供的 summary/content，不意味着可以显示模型未提供的内部推理。

证据：T/chatwidget/protocol.rs:82、T/chatwidget/streaming.rs:232、276、T/history_cell/messages.rs:347、629、648；T/history_cell/tests.rs:2915、2935 有直接断言。

### 6.2 回答流有稳定区和可变尾部

StreamCore 累积 Markdown；完整换行后的源文本才进入流式渲染，未结束的半行先缓冲。已稳定部分通过提交动画进入 scrollback；表格等后续内容可能改变先前布局的部分留在 active stream tail。表格结束或消息完成后统一规范化，不应把这个过程理解成每个 token 直接落终端。

消息完成以完整 item 文本为权威，补齐丢失的 delta；一串 AgentMessageCell 由 ConsolidateAgentMessage 合成保留源 Markdown 的 AgentMarkdownCell，供 resize 重画。这个 consolidation 是显示模型整合，不是用户意义的折叠。

证据：T/streaming/controller.rs:1、127，T/chatwidget/streaming.rs:26、127、451，T/app/agent_message_consolidation.rs:25。

### 6.3 最终回答何时出现

答案 delta 到达就进入流式展示，不等 TurnCompleted。进入新回答流前 flush 活动工具组，若确有工作活动且需要分隔，则插 FinalMessageSeparator。commentary 完成后可以恢复 Working；final_answer 或旧协议无 phase 的回答不会按 commentary 的规则恢复状态。

TurnCompleted 会补处理尚未完成展示的最后 final answer，清理运行态、flush 已完成命令组，并在适用条件下插耗时/运行指标分隔。Worked for 标签仅在超过 60 秒时出现；不是每个回合固定存在的折叠标题。没有遍历整轮历史、隐藏所有过程的步骤。

证据：T/chatwidget/streaming.rs:314、451，T/chatwidget/protocol.rs:270，T/chatwidget/turn_runtime.rs:104，T/history_cell/separators.rs:27。

## 7. 与用户设想的精确对应

| 用户设想 | 本地是否已有 | 准确解释 |
| --- | --- | --- |
| 工作时流式工具反馈 | 有 | 开始/输出 delta/完成驱动当前单元，但不同工具类型的显示丰富程度不同 |
| 点的颜色代表结果 | 部分符合 | Exec/MCP 有绿/红/运行指示；探索组不是每个调用独立点 |
| 每个工具一结束自动折叠 | 不完全 | 连续成功命令精简，失败和用户 shell 保留，MCP另有策略 |
| 折叠后原地展开 | 本地没有 | Ctrl+T 打开独立详情页 |
| 整轮思考结束自动收起全部过程 | 没有 | 仍留历史过程/摘要，通过分隔和停止状态突出回答 |
| 最终回复正常流式展示 | 有 | 回答 delta 即展示，完成事件负责规范化和补全 |
| 需要时回看详情 | 有 | transcript 包含已提交历史和实时尾部；受上游记录和有界缓存限制 |

这说明本地可以作为“主区精简、独立详情页”的参考，但不能作为“整轮可交互活动树”的直接样板。究竟采用哪种体验留给后续比较和交互讨论，本报告不预先决定 CodebaseAgent 的状态模型或布局。

## 8. 场景闭环与边界

| 场景 | 状态/渲染处理 | 用户结果与证据 |
| --- | --- | --- |
| 两次顺序成功命令 | 第一条留 active；第二条并入；成功前缀摘要化 | 先 Ran 1 + Running，再 Ran 2；Ctrl+T 仍有两个命令和结果。exec_flow.rs:5 |
| 成功后失败 | 成功前缀可精简，失败单独显示，组结束时提交 | 红色失败不被藏入成功计数。exec_flow.rs:173 |
| 并发探索一条失败，另一条仍运行 | 按 call_id 完成；is_active 仍 true，不能提前把整组完成 | 仍能看见尚未结束的工作。exec_flow.rs:244、model.rs:168 |
| 收到未配对完成事件 | 有无关 active Exec/MCP 时创建独立完成历史，不覆盖当前活动 | 避免结果串到错误调用。command_lifecycle.rs:401、exec_flow.rs:825 |
| 工具期间收到流式回答或模态请求 | 先 flush/按FIFO延期，再切换显示职责 | 不倒置开始结束顺序，不让旧已完成组压住注意力请求。streaming.rs:423、exec_flow.rs:397 |
| 用户打开详情时工具还在执行 | 活动单元投影成 live tail，revision更新可见内容 | 不需等工具完成才在详情页看到它。pager_overlay.rs:764 |
| 详情页向上阅读时继续出结果 | 非底部位置不自动回底，底部读者则继续跟随 | 减少阅读跳动。pager_overlay.rs:780、测试1483 |
| 取消/终止 | finalize_turn 清掉预览尾部，活动 Exec/MCP 标失败并提交，清运行状态与hook | 不永久保留运行动画；命令取消可能显示失败色，不是独立取消节点。turn_runtime.rs:315、chatwidget.rs:1406 |
| 后端可重试错误 | 状态栏显示重试信息，未当普通完成处理 | 重试阶段仍有反馈。protocol.rs:126、streaming.rs:302 |
| app-server断开 | 添加错误，发 FatalExitRequest | 不能伪装任务成功。app/app_server_events.rs:80 |
| 长进程在回合完成后仍存在 | running_commands 与 unified_exec_processes 不是同一个生命周期 | 回合结束不必等于后台进程终止，footer有自己的存续规则。exec_flow.rs:1793 |
| resize时正在流答案 | 重新计算流宽度；稳定历史从HistoryCell源重建；完成后必要时再次canonical reflow | 不拿旧宽度的终端行当唯一源。resize_reflow.rs:344、418 |
| overlay开着时resize | overlay自己按宽度重画，主scrollback reflow延期 | 关闭记录页后再恢复主区，不同时争同一画布。resize_reflow.rs:414 |
| 大历史恢复 | 初始回放显示行有上限；记录页可分页加载更早内容 | “当前未加载”区别于“没有历史”；页面有loading/partial/failed提示。history_pagination.rs:18、pager_overlay.rs:894 |

## 9. 恢复、持久事实与测试覆盖

### 9.1 恢复不是保存一张折叠后的截图

运行时有三类不同事实载体：app-server 的 ThreadItem/Turn，App 的 HistoryCell 历史，以及终端当前绘制行。主线程恢复/切换通过 replay 将服务端 item 再投影到 ChatWidget；成功 Agent/UnifiedExecStartup 命令重新走分组，失败/拒绝保持可见。当前未完成调用也有专门恢复分支，不能统一当已完成事件播放。

另有 thread_transcript.rs::thread_items_to_transcript_cells 用于记录加载/预览及旧页转换。这个投影并非重演完整实时动画：CommandExecution 可以用 $ command + status + output 的 PlainHistoryCell，MCP fallback 只给 server/tool/status；reasoning 也以该转换自己的规则建立单元。因此不能承诺“重启后全部工具详情与实时页逐像素一致”，更不能说 raw或transcript恒等于原始服务端事件。

证据：T/chatwidget/replay.rs:129、149；T/thread_transcript.rs:84、196；T/app/history_pagination.rs:57；T/app_server_session/history.rs、rollout_history.rs 提供历史载入与兼容路径。

窗口缩放和 raw切换使用 HistoryCell 重投影；原始终端滚动行不是唯一数据源。历史保留行数上限只约束该次绘制产物；记录页中的“更早历史”还由 app-server分页状态决定，两个边界不能混为一谈。

### 9.2 已有自动化证据入口（本次未运行）

| 主题 | 文件/测试 | 静态证据说明 |
| --- | --- | --- |
| 成功精简并保留详情 | T/chatwidget/tests/exec_flow.rs:5 compact_command_activity_groups_successes_and_preserves_full_transcript | 断言 Ran 1/2，并核对两条 $ 命令及输出仍在 transcript |
| 来源与失败 | 同文件:173、275 | 手动 shell、失败、回放拒绝不被成功组吞没 |
| 并发与组上限 | 同文件:244、365 | 失败后仍保持其他活动；32已完成flush，33并发探索可留到结束 |
| 孤儿完成 | 同文件:825、886 | 不冲掉无关运行组，重叠探索完成正确归属 |
| 后台终端 | 同文件:999、1024、1740、1793 | 完成后迟到事件抑制；中断/回合完成与后台进程存续分开 |
| reasoning可见性 | T/history_cell/tests.rs:2915、2935 | 纯标题主显；标题+换行正文主显，反证“一律隐藏” |
| reasoning重复与恢复 | T/chatwidget/tests/history_replay.rs:1361、1418 | live完成避免重复，空部分处理 |
| 记录页实时与滚动 | T/pager_overlay.rs:1256、1340、1446、1483、1696 | 实时尾部、同key不重复计算、底部跟随/手动位置、翻页连续 |
| 活动布局缓存 | T/chatwidget/rendering_tests.rs | 缓存复用、失效及底部溢出快照 |
| 流式文本 | T/streaming/controller.rs、render_tests.rs、code_fence_tests.rs | 稳定区/尾部、Markdown表格及代码块 |
| resize与完成重排 | T/app/resize_reflow_tests.rs；T/app/snapshots/ 中 required_stream_reflow 相关快照 | 缩放与流式完成重建、overlay期间延迟 |
| 帧调度 | T/tui/frame_requester.rs:199、248 | 合并多个请求、120fps上限 |
| 底层绘制 | T/custom_terminal.rs:1013、1033、1078 | 已知尺寸不反复查询、resize用事件尺寸、只更新变动字符单元 |

### 9.3 明确未证明的部分

- 没有进行真实终端实测，不能给出闪烁、帧率、鼠标滚轮兼容或阅读舒适度的实测评价。
- 并发 Exec 的匹配规则与测试已追踪；MCP使用一个活动槽及独立完成回退，不据此承诺任意多工具交错时都有唯一、可展开的节点树。需要这种保证时应独立用事件序列验证。
- 未审计后端所有事件生产和持久化实现；渲染闭环以 app-server给到的事件/ThreadItem为边界。UI完整投影不代表服务端未截断。
- 本报告没有把全仓插件、登录、模型设置、宠物/图像协议、所有弹窗控件逐一展开；它们的位置已在框架层标明，但不属于活动记录链路的完整性要求。
- 本地与上游版本不同；若准备复用上游活动组交互，需使用另份对比报告的上游固定版本，重新对齐相关框架变化，不能直接按本报告目录寻找新组件。

## 10. 留给下一轮讨论的启示（非实施决定）

本地代码能支持一个清晰的体验选择：工作区保持低噪声摘要，Ctrl+T提供可追溯记录。它付出的成本是用户需要切页，且“一个节点的详情”与“整个过程的回看”并非同一操作。

如果 CodebaseAgent 最后选择 Codex App式逐层折叠，真正新增的是活动组边界、展开状态、焦点、阅读位置保护和完成后的自动策略；彩色点与摘要文本只是这一模型的可见结果。如果选择本地 CLI式主区+记录页，则要明确主区省略哪些事实、详情从哪里取、哪些失败绝不省略。两种路线都应先定体验，再考虑代码结构；此轮只完成研究，不修改任何现有功能。
