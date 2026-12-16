# 调查依据

## P8 背景、宿主边距与底部层级核对（2026-10-07）

- [用户截图](assets/p8/user-baseline.png)的外围黑色留白 RGB(12,12,12)，旧正文背景 RGB(16,20,25)，旧输入背景 RGB(19,27,34)。`draw` 已填满字符网格，网格外宿主留白无法由 Ratatui 重绘。只读检查 Windows Terminal 的外观字段，默认与相关 profile 均未显式配置 padding/background；未改设置。
- [Windows Terminal 官方外观说明](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/profile-appearance)给出默认 padding 为 `8, 8, 8, 8`。本次采用与截图宿主一致的固定深色底色；不承诺任意终端配色自动融合。
- [OpenCode 主题文档](https://opencode.ai/docs/themes/)区分基础、面板和元素背景，也支持终端默认色。源码固定为 `ecc4916b5a9608c30e6dd58a67f2137b594407ca`：[会话布局](https://github.com/anomalyco/opencode/blob/ecc4916b5a9608c30e6dd58a67f2137b594407ca/packages/tui/src/routes/session/index.tsx)使用左右及底部留白；[输入组件](https://github.com/anomalyco/opencode/blob/ecc4916b5a9608c30e6dd58a67f2137b594407ca/packages/tui/src/component/prompt/index.tsx)用元素背景、内边距及提示行间距组织层级。借鉴空间组织，没有复制代码。
- 本地 Codex 对照仍为前文的 `f3c3fe7ebbb18ac70e77e65322c4d33e4c113f85`；`codex-rs/tui/src/bottom_pane/footer.rs` 和 `chat_composer.rs`按宽度选择帮助提示。本次同样选择可完整容纳的快捷键组合，不在窄窗口截断键名。
- 产品验证与生成方式见 [P8图像说明](assets/p8/README.md)；合成缓冲证明布局和颜色，不等于用户宿主终端效果验收。

此文件保存本次改造的起点及可复查入口，不定义目标交互。调查截至2026-09-29；没有对竞品进行本机终端实测。

## 当前界面

[基准截图](assets/2026-09-29-tui-baseline.png)来自用户：顶部状态/容量，左侧对话约55%，右侧时间线及工具详情约45%，底部输入及帮助行。截图中的红框标记对话滚动条。

图片 SHA256：`D4CAD88C29BCD848BF897C1DEC79BBF7DB789B2E9227FA9A6BEA7BFA8517B2CF`。它是现状，不是目标效果图。已保存为本任务相对路径，不依赖原剪贴板目录。

## 本地静态分析结论

源码入口：[src/tui.rs](../../../src/tui.rs)。行号是调查时定位，后续改动以符号为准。

| 事实 | 证据 | 对任务的影响 |
| --- | --- | --- |
| 布局固定55/45，右栏再上下分区 | draw_body，约1341行 | 改成可选观察栏主要在界面层 |
| 重新换行只保留显示行offset | ConversationLayoutCache、ScrollViewport::set_dimensions | 面板切换会改变宽度，需要阅读锚点 |
| Tab无条件在输入与时间线间切换 | TuiState::handle_key，约724行 | 隐藏栏后需同步调整焦点、帮助与鼠标区域 |
| 运行过程主要在时间线展示 | begin_turn、observe、finish_turn | 主界面需保留简短进度反馈 |
| 新trace会更新选中时间线项 | observe，约1053行 | 若用户主动阅读旧事件，需避免新事件抢走选择 |
| 按下与拖动共用整轨道绝对映射 | handle_mouse、move_to_track_row | 没有抓取点，按住滑块可能先跳动 |
| 滑块与内容偏移范围不同 | draw_body中的ScrollbarState；锁定ratatui-widgets 0.3.2 | 显示到底位置与内容实际到底不一致 |

可复算反例：内容100行，视口与轨道20行。内容最大偏移80，但当前滑块在轨道0-based第13至15行，下方还空4行。按住该滑块第13行会把偏移从80变成54；顶部按住滑块第2行会从0跳到8。

已有测试 `conversation_scrollbar_can_be_clicked_and_dragged` 固化了绝对映射；`conversation_draws_a_scrollbar_thumb_only_for_overflowing_content` 只检查出现滑块。未覆盖抓取不跳、端点一致和布局切换阅读位置。

这不证明实际终端的渲染延迟；延迟、终端鼠标事件差异仍需实测。滚轮现为每事件3行，不预设必须引入加速度。

## 外部参考及使用范围

- 主参考：[OpenCode会话布局源码](https://raw.githubusercontent.com/anomalyco/opencode/dev/packages/tui/src/routes/session/index.tsx)。本次读取的dev分支使用宽度大于120列作为宽屏判断、侧栏42列，并有自动与手动控制。参考其空间组织，不照搬阈值、侧栏业务内容或输入框位置。
- 滚动配置：[OpenCode TUI说明](https://opencode.ai/docs/tui/)。
- 滑块算法参考：[OpenTUI Slider源码](https://raw.githubusercontent.com/anomalyco/opentui/main/packages/core/src/renderables/Slider.ts)。其main分支保存抓取点；未核验OpenCode发布包对应依赖版本。
- 阅读锚点参考：[Codex TranscriptView源码](https://raw.githubusercontent.com/openai/codex/main/codex-rs/tui/src/transcript_view.rs)。这只是分析依据，不把第二套产品交互混入主参考。
- 跟随提示参考：[Claude Code全屏说明](https://code.claude.com/docs/en/fullscreen)。

分支源码未固定提交SHA，因此只是调查快照，不保证与用户安装版一致。本任务没有获得OpenCode目标截图；INTERACTION中的结构图是本项目原创提案，不声称是竞品截图复刻。

## Session恢复展示专项排查（P3后）

用户报告恢复后出现较多System/out类条目、旧timeline没有恢复，具体原文未留存。scroll_audit独立只读调查，未读取用户真实会话或凭据，未改源码。以下解释有源码支持，但不代表复现用户当时所有异常。

恢复链：`main::run_managed_tui`打开store并创建新Session → `thread_store::open`分别构造模型restored_history、展示display_history、本次修复recovery_events → `thread_store/projection::project_display_history`逐工具批次/Output生成ToolCalls/ToolOutput → `Agent::restored_session_view`转为RestoredConversationEntry → `TuiState::new`生成System文案。

恢复后新增的常见文案包括：`Recovered tool activity: N call(s).`、`Recovered tool output: completed.`、恢复条目数与当前Session说明。实时Conversation主要追加问答与终态；恢复时却逐项展示工具审计摘要，因此产生恢复前后的展示不一致。字符串仅写入UI conversation，没有回流模型History或回写持久日志；没有证据证明恢复导致模型History污染或重复追加这些文案。

可复算最小场景：一轮问题→一个工具批次/调用→成功Output→回答。恢复后可生成7个Conversation条目：恢复说明、旧Session分隔、问题、工具活动、工具输出、回答、当前Session说明，其中4个以System开头。此数量来自确定性代码映射，不是终端截图实测。

timeline初始化为空，只加入此次open的recovery_events。当前[界面契约](../../contracts/INTERFACE_CONTRACT.md)明确不持久Trace；正常结束后恢复没有修复动作，旧timeline为空属于既有能力边界。首次悬空调用恢复可产生未知结果/中断修复事件，二次恢复不重复修复，因此也可能为空。持久Call/Output不包含完整queued/admitted/started/finished观测序列，不能拼成原timeline并冒充重放。

离线检查已通过：

- `cargo test --offline --test m3_1_thread_recovery completed_thread_facts_are_rebuilt_for_a_fresh_session -- --exact`：1通过。
- `cargo test --offline --test m3_2_crash_recovery dangling_call_is_repaired_once_and_projected_as_unknown_output -- --exact`：1通过。

两项证明工具事实恢复和修复幂等，不是TUI文本渲染测试。源码入口：[展示投影](../../../src/thread_store/projection.rs)、[Agent恢复视图](../../../src/agent/mod.rs)、[TUI构造](../../../src/tui.rs)。

调查时建议单独处理恢复展示：主对话不逐条堆正常工具摘要，保留问答、checkpoint、失败/中断/未知结果等必要语义，详细工具历史另设明确标注的入口；timeline空态解释旧Trace未保存。2026-10-07用户已选择先做现有事实展示、更完整Trace持久化延期，当前决定与启动条件以STATUS为准。

## Codex持久化与诊断Trace对照（2026-10-07）

用户明确要求以Codex为对照，因此只读访问工作区之外的本地学习仓库 `E:\Program\agentLearning\codex`。旧文档中的 `D:\Program\codex` 已不存在；实际版本为 `f3c3fe7ebbb18ac70e77e65322c4d33e4c113f85`，分支 `learning/codex-source-study`。以下结论只覆盖该源码快照，不宣称覆盖当前发布版或桌面客户端所有后端；未运行Codex、未读取真实会话或凭据。

### 常规会话记录不是全部实时事件

- `codex-rs/thread-store/README.md`：ThreadStore负责会话存储；本地实现使用rollout JSONL保存历史，SQLite可用时保存可查询元数据。
- `codex-rs/rollout/src/policy.rs::should_persist_response_item`：保存消息、工具调用及结果、压缩等ResponseItem；部分类型被排除。
- 同文件 `should_persist_event_msg`：保存TurnStarted/TurnComplete/TurnAborted、TokenCount等事件；按Legacy/Paginated模式选择旧消息事件或ItemCompleted。ItemStarted、ExecCommandBegin、ExecCommandOutputDelta、McpToolCallBegin、StreamError等显式归为非持久事件。排除某个过程事件不意味着它的最终结果也未保存。
- 因此常规会话日志包含恢复所需事实与部分生命周期信息，但不是所有实时事件的完整原样重放。不能从恢复后可见工具记录反推其全部排队、开始、流式输出过程已经保存。

### 更细的诊断Trace是另一条可选路径

- `codex-rs/rollout-trace/README.md`：诊断记录默认不启用，设置 `CODEX_ROLLOUT_TRACE_ROOT` 后保存本地bundle；不是常规会话恢复日志，也不是遥测上传。
- `codex-rs/rollout-trace/src/thread.rs::start_root_or_disabled` 与 `core/src/session/session.rs` 的实际装配：没有环境开关时使用Disabled上下文；初始化失败记录警告后关闭诊断，不能使主会话不可用。
- `core/src/tools/tool_dispatch_trace.rs`、`tools/registry.rs`：生产工具分发接入开始、完成/失败的诊断记录；不是仅有README或测试中的方案。
- `codex-rs/rollout-trace/src/raw_event.rs`：记录模型请求开始/完成/失败/取消、工具、代码执行单元、压缩等已接线边界。README还描述终端与多Agent关联；这不构成“所有内部事件均无遗漏”的保证。
- `writer.rs`：写入顺序号及时间，先写payload再写引用它的事件。bundle由 `manifest.json`、`trace.jsonl`、`payloads/*.json` 组成；可用离线reducer产生 `state.json` 语义图，区分模型可见对话和运行时对象。
- 诊断路径为best-effort；不能把它当作强一致、必达的会话事实提交协议。另有 `codex-rs/otel` 负责OpenTelemetry日志/Trace/指标，与恢复日志、上述本地bundle分属不同用途。

### 对本任务的启示

源码支持将恢复事实展示与运行诊断分开，不能据此直接采用Codex的存储格式、启用方式或失败策略。P6先复用现有Call/Output改善人可见展示；更完整的运行Trace进入Deferred，待具体诊断需求出现后定义事件集合、顺序、失败语义与保留策略。没有记录的旧过程无法事后补回，诊断信息不回流模型History、不重放工具。

## P7库选型与流式兼容核对（2026-10-07）

本节记录P7实施前的核查：用户要求通用三方方案及未来流式渲染边界，调查阶段仅只读研究与任务计划记录。此后实施与验证结论见STATUS的P7交付记录，不能把下面的调查基线当作实现后的当前状态。

### 第三方方案

- [pulldown-cmark项目说明](https://github.com/pulldown-cmark/pulldown-cmark)及[OffsetIter API](https://docs.rs/pulldown-cmark/latest/pulldown_cmark/struct.OffsetIter.html)：CommonMark解析与显示分离，`into_offset_iter()`提供Event和原文Range。可保留本工程原文阅读锚点；它本身不是Ratatui控件，也不是追加网络数据的增量解析协议。当前API文档版本0.13.4。
- [tui-markdown API](https://docs.rs/tui-markdown/latest/tui_markdown/)及[crate说明](https://docs.rs/crate/tui-markdown/latest)：0.3.10可从Markdown生成Ratatui Text，支持样式定制及可选syntect高亮；依赖pulldown-cmark ^0.13、ratatui-core ^0.1，与本工程Ratatui 0.30系列的依赖线相符，但尚未做工程接入编译。项目说明仍称实验性Proof of Concept。公开转换结果为Text，未提供本工程需要的原文Range或流式生命周期接口，因此不能仅接入`from_str`就宣称阅读锚点与流式兼容完成。
- 推荐以pulldown-cmark承担语法解析，本工程只维护有源位置的薄显示投影、换行、样式和视口；tui-markdown作为可行渲染候选及外观参考，不复制其代码。具体依赖版本、语法覆盖和编译适配在实施时验证，不把本轮推荐写成已实现能力。

### 当前源码的耦合点

- `src/model/deepseek.rs::sample_with_usage`已经使用`exec_chat_stream`，但忽略Chunk等中间事件，仅在End时聚合内容并返回完整ModelSample；传输流式不等于UI流式。
- `src/tui.rs`以`Vec<String>`保存对话，角色从字符串首行推断，`finish_turn`追加完整回答。`ConversationLayoutCache`仅按entry_count与width重建；同一条消息内容增长但数量不变时，不会使布局失效。
- P7需要让渲染输入明确消息身份、原文、内容版本、内容类型及交付状态；消息版本变化与宽度变化都可使对应布局重算。阅读锚点仍指向消息身份和原文UTF-8位置，不指向修饰后的显示行。

### Codex对照与边界

本地Codex仍为`f3c3fe7ebbb18ac70e77e65322c4d33e4c113f85`，只读查看 `codex-rs/tui/src/markdown_stream.rs`、`streaming/controller.rs`和`tui/Cargo.toml`：使用pulldown-cmark；原文累积、渲染与流式控制分开。collector以换行作为提交源文本的更新边界，controller区分稳定区域与可变尾部，并对表格保留可变尾部；最终从完整原文重渲染。换行不是所有Markdown结构都永久稳定的证明，表格、Setext标题、后置引用等需要跨片段上下文。

本工程可借鉴原文与显示分离、活动消息更新和完成后统一渲染的边界，不复制其滚屏动画队列或完整流式控制器。未来初版可按合并后的更新重渲染当前活动回答，历史回答继续缓存；确认正确性与实际成本后再选择稳定前缀优化。
