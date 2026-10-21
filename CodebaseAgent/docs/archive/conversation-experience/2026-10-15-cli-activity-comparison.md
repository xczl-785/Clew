# CLI 活动过程展示比较：折叠、摘要与详细记录

本包保留已结束的P1–P5与SDK流式切片的设计和调研来源（traceback-only）。阶段证据见[收束记录](../2026-10-16-conversation-and-model-closure.md)，当前行为见[界面契约](../../contracts/INTERFACE_CONTRACT.md)。未采纳推荐仍是历史候选，不因归档变为接受或已实现；后续启动只看[STATUS](../../STATUS.md)。

日期：2026-10-15。用途：为 CodebaseAgent 对话体验讨论提供外部事实，不是实施方案或已接受设计。追加引导不在本轮范围。

## 结论

**终端 Agent 已经在使用折叠，而且有原地重新展开的真实实现。不能以“各家 CLI 都没有做”为由排除该方向。**

按用户追加要求，Codex 当前能力以上游 main 固定快照为参照，本地旧快照只作版本差异说明。

本轮比上一轮快速回答更进一步：Claude Code 的 fullscreen 模式明确支持点击单条工具结果展开、再次点击收起；OpenCode 当前开发分支具有单工具、reasoning、探索组和低详细度活动组的多层折叠；Codex 当前上游也存在实际活动组展开状态和输入处理，不只是快捷键说明。

但有一个重要版本差：用户提供的本地 Codex 仓库与当前上游实现不同。**本地主要是成功命令摘要与独立 transcript 详情，上游已引入可交互活动组。** 两者必须分开讨论。

“默认收起、需要时展开”已证实；“先自动全部展开，工具完成即收起，整轮结束再把所有过程收成一块”尚未证实为三家的统一行为。默认折叠与完成时强制折叠不是一回事。

## 证据范围与版本

| 对象 | 本轮依据 | 可以下的结论 |
| --- | --- | --- |
| Codex 本地 | `D:\Program\codex`，HEAD `477cbd9e21e395973b765243f56a8b3a1a2573ac`；同轮源码分析代理静态核查，工作树 clean | 该本地快照的实际逻辑；详见同轮 Codex 渲染专项报告 |
| Codex 上游 | 官方 GitHub main，固定 `bb64b894fd67158be0f874872e6d7bfe717e7368`；读取动作目录、disclosure 与分组源码 | 上游该提交存在相关实现；未确认发布版本或用户安装版本 |
| Claude Code | 官方 Interactive mode、Fullscreen rendering 文档，2026-10-15 访问 | 当前文档承诺的体验；fullscreen 仍标为 research preview，classic 与 fullscreen 不混同 |
| OpenCode 文档 | 官方 TUI 文档，2026-10-15 访问 | 文档列出的命令与语义 |
| OpenCode 上游 | 官方 dev，固定 `bdf4793286f754a1ba9827ca5dea1f0bdad63f12`；源码及已有测试静态阅读 | 该开发快照的分组与展开实现；未确认发布版本 |

本轮没有启动 CLI、没有调用模型、没有进行鼠标或键盘实测，也没有编译。文中的交互例子来自文档或源码推导，不是录屏观察。官方仓库 issue 只用于寻找源码位置，不作为最终能力结论的依据。

## 先区分五种“收起”

| 机制 | 用户看到什么 | 是否等于用户最初设想 |
| --- | --- | --- |
| 单条原地折叠 | 一条工具摘要，展开后仍在同一位置显示参数/输出 | 对应工具节点层 |
| 活动分组折叠 | 多条工具或 reasoning 合成一组，展开看到成员 | 对应过程区，但组未必是一整轮 |
| 全局显示设置 | 所有 reasoning 或工具详情一起改变显示方式 | 不具备逐条独立选择的同等语义 |
| transcript 详细视图 | 切到详细记录页面，再返回主对话 | 能追溯，但不是原地展开 |
| 自动摘要/截短 | 长输出只显示少数行，或多次成功操作显示计数 | 是否可展开要另查；不能仅凭简短外观判断 |

另外，界面折叠不等于模型上下文压缩。OpenCode 的 `/compact` 与 `/thinking`、`/details` 是不同功能。

## 体验对照

| 观察维度 | Codex 本地快照 | Codex 上游快照 | Claude Code 当前文档 | OpenCode dev 快照 |
| --- | --- | --- | --- | --- |
| 运行中反馈 | 活动 cell、状态与命令内容随事件刷新 | 活动组和 live transcript 保持更新 | 文档涉及工具实时输出及进行中 shell 进度 | spinner、运行标签，区分 preparing/running |
| 单条工具原地展开 | 本轮核查未见对应交互；详细输出走 transcript | 有活动 disclosure；不据此断言每一种工具均可展开 | fullscreen 明确支持工具调用与结果一起点击展开 | GenericTool 的输入/输出可点击展开，Shell 有截短/展开 |
| 多条活动合并 | 已完成成功命令前缀汇总，剩余运行/失败保留 | 兼容 exploration/computer 活动组 | MCP 调用默认可合成一行；详细记录查看成员 | exploration/reasoning/instructions 分组；low 额外包 activity 组 |
| reasoning | 流式标题进入状态；完成后按标题结构决定主视图或 transcript 显示 | 隐藏 reasoning 可进入兼容活动组的详情 | 本轮未单独证实 reasoning 的纯显示开关；勿把模型思考开关当显示开关 | thinking hide 默认摘要，可单独展开；也有全局模式 |
| 完成自动收拢 | 命令成功后可进入摘要，不是整轮过程折叠 | 默认未展开，已展开活动进入历史时保持身份与展开状态 | 默认收起部分内容；未证实“完成后强制收起所有已展开项” | 默认折叠，完成更新标题/计数；未见以完成状态强制重置展开的逻辑 |
| 最终回答 | 分隔线与独立回复；不是整体过程卡片 | 本轮只确认活动组机制，不宣称整轮统一折叠 | fullscreen 的 /focus 可只留最近提示、工具摘要和最终回答 | 正文不进 low activity 分组，并结束连续活动段 |
| 详细回看入口 | Ctrl+T transcript overlay | transcript overlay + 活动聚焦/展开 | Ctrl+O transcript；fullscreen 单条点击；classic 的 Ctrl+E 显示全部 | 分组或工具点击；全局模式与导出也可用于回看 |

以上“未证实”表示证据边界，不表示产品不支持。

## Codex：必须保留本地与上游的区别

### 本地：主对话摘要 + 详细 transcript

同轮源码核查得到的路径：

- `codex-rs/tui/src/exec_cell/render.rs:187`，`display_lines` 决定主视图表示；`:249` 的 `compact_group_display_lines` 将已完成且成功的命令前缀变为计数摘要，提示 Ctrl+T 查看。后续仍运行或失败的成员继续逐条显示。
- `exec_cell/model.rs:91` 的 `add_call` 与 `:168` 的 `should_flush` 管理命令组边界；32 条完成命令封组。Agent/UnifiedExecStartup 与 UserShell 的压缩策略不同，不能解释为所有工具普遍自动折叠。
- `app/input.rs:350` 的 `open_transcript` 打开独立 overlay；`pager_overlay.rs` 负责详情阅读。
- `tui/event_stream.rs:250` 丢弃鼠标事件，因此不能根据摘要行推断它支持点击展开。终端滚轮可能映射为方向键，那是另一条机制。

reasoning 也不是一律隐藏。`chatwidget/streaming.rs:232` 累积增量并用加粗标题更新状态；`:276` 完成后生成 cell。`history_cell/messages.rs:629` 与 `:648` 根据标题结构决定正文是否仅出现在 transcript。带标题正文与无标题正文的显示结果不同。Ctrl+T 的活动尾部也不包含尚未完成的 reasoning_buffer，因此不能理解为实时逐字查看思考正文。

可核验例子：连续多次成功命令在主视图出现 “Ran N commands” 摘要，失败成员仍保留；按 Ctrl+T 查看记录。这个例子说明**信息被压缩显示但仍可追溯**，并不说明主视图有可选中展开的组。

### 上游：具有真实 disclosure 状态和交互

[keymap 动作目录](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/keymap_setup/actions.rs) 提供 `focus_activity`。进一步检查 [disclosure.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/transcript_view/disclosure.rs)：

- `Disclosure.expanded` 保存展开成员标识；默认集合为空。
- `handle_disclosure_key` 先聚焦活动，Accept 切换，MoveLeft 收起，MoveRight 展开，上下移动到其他活动。
- 该处理仅适用于 Rich、非 detailed 等满足条件的视图，不能泛化到所有模式。
- `sync_live_activity` 用稳定成员标识跟随 live 到历史的转换；已展开状态不会简单因为结束而丢弃。
- `toggle_activity` 重新计算布局并保留阅读锚点，折叠涉及阅读位置而不只是隐藏几行。

[chatwidget/activity_groups.rs](https://github.com/openai/codex/blob/bb64b894fd67158be0f874872e6d7bfe717e7368/codex-rs/tui/src/chatwidget/activity_groups.rs) 将隐藏 reasoning 和终端交互记账吸收进兼容的 exploration/computer 活动组，详细模式保留原始顺序。因此不能从“有活动组”直接推到“一次用户请求的所有工具和文本都会收成一个块”。

这组源码足以确认存在交互式折叠；本轮没有追完上游每个工具类型及默认键位的适用矩阵。完整渲染专项见[Codex 渲染分析](2026-10-15-codex-cli-activity-rendering.md)，由另一代理独立整理最新版 main 框架与本地差异。

## Claude Code：classic 与 fullscreen 是不同体验

[Interactive mode](https://code.claude.com/docs/en/interactive-mode) 明确说明 Ctrl+O 打开 transcript，显示更完整的工具执行记录，也展开默认合并的 MCP 调用行。classic 中的 Ctrl+E “显示全部”不适用于 fullscreen。

更强的证据来自 [Fullscreen rendering](https://code.claude.com/docs/en/fullscreen)：

- 工具调用和结果可一起点击展开，再次点击收起；只对有更多内容可展示的消息生效。
- 全屏使用 alternate screen buffer，应用拥有滚动区域；原生终端回滚与应用内滚动不同。
- /focus 提供更安静的视图：最近提示、工具调用摘要与最终回答。
- 向上滚动暂停自动跟随，完成输出不会强行把阅读者拉回底部。
- 禁用鼠标后会失去点击展开，详细 transcript 仍是另一条阅读路径。

**对最初疑问的回答非常直接：至少在其 fullscreen 模式下，终端中已经有“折起来以后再原地展开”。** 但不要将 fullscreen 的能力归到 classic，或将 research preview 当成所有安装环境的默认形态。本文没有从文档推导通用的完成后自动折叠时机。

## OpenCode：文档显隐之外，还有分层折叠

[官方 TUI 文档](https://opencode.ai/docs/tui/)列出 /details 工具详情显隐与 /thinking reasoning 显示；后者不改变模型是否思考。若只读这页，会低估当前开发源码的交互能力。

固定 dev 提交的主要证据：

| 源码 | 核实内容 |
| --- | --- |
| [index.tsx](https://github.com/anomalyco/opencode/blob/bdf4793286f754a1ba9827ca5dea1f0bdad63f12/packages/tui/src/routes/session/index.tsx#L237) | thinking 默认 hide；默认 verbosity 来自 medium；high 默认展开 exploration/instructions，其他组默认收起；每组显式展开状态优先 |
| [grouping/session.ts](https://github.com/anomalyco/opencode/blob/bdf4793286f754a1ba9827ca5dea1f0bdad63f12/packages/tui/src/routes/session/grouping/session.ts) | low 将连续工具、reasoning、指令加载包成 activity；正文和 question 等构成边界 |
| [group-view.tsx](https://github.com/anomalyco/opencode/blob/bdf4793286f754a1ba9827ca5dea1f0bdad63f12/packages/tui/src/routes/session/group-view.tsx) | ActivityGroup、探索/思考组都有鼠标切换；等待权限的工具保留在折叠组之外 |
| [activity-summary.ts](https://github.com/anomalyco/opencode/blob/bdf4793286f754a1ba9827ca5dea1f0bdad63f12/packages/tui/src/routes/session/activity-summary.ts) | 尚未完成时显示运行标签；完成项按类别计数，仍有活动时保留运行状态 |
| [message-parts.tsx](https://github.com/anomalyco/opencode/blob/bdf4793286f754a1ba9827ca5dea1f0bdad63f12/packages/tui/src/routes/session/message-parts.tsx) | reasoning 在 hide 模式以一行摘要起步，点击打开正文，避免先展开后收起带来的布局跳动 |
| [session-verbosity.test.ts](https://github.com/anomalyco/opencode/blob/bdf4793286f754a1ba9827ca5dea1f0bdad63f12/packages/tui/test/cli/tui/session-verbosity.test.ts) | 已有测试明确正文打断 activity、question 独立、失败工具计入完成数量、权限项保持可见；本轮只读未运行 |

同一 index.tsx 的 GenericTool（2577 行起）也维护独立 expanded：默认只显示工具摘要，存在输入或输出时可点击查看详情；错误使用 ✗，成功使用 ✓，运行使用 spinner。Shell 则保留有限行预览并按需展开，说明“折叠”并非全产品只有一种样式。

源码推导例子：low 模式下，思考 → 读文件 → 搜索 → shell → 正文，可呈现一个连续活动摘要及独立正文；点击摘要后看到子组和工具。若中间输出一段正文，活动段会被切开，**因此 activity 不等于整轮 turn**。

还有一个值得保留的反例：低详细度摘要把失败调用也计入类别数量，并不自动获得“失败红点仍显著可见”的保证。用户最初提出的失败可见性需要以后独立讨论，不能认为借鉴分组就一并解决。

## 对下一轮讨论的直接影响

现在已有足够证据排除“CLI 没人做，所以不要做”的前提。接下来比较体验时，真正有区分度的是：

1. 以单工具、连续活动段还是整轮请求为收起单位。
2. 从开始就展示摘要，还是先展开并在完成时自动收起。
3. 用户手动展开之后，后续事件是否保留其阅读选择。
4. 失败、等待用户操作等情况，在摘要中留下多少信息。
5. 主对话原地展开与独立详细记录如何配合。

这五项只是由外部证据提出的讨论轴，不构成 CodebaseAgent 的实现决定。本轮仅新增本报告，不改生产代码、契约、架构、状态文件或其他线程的重构内容。
