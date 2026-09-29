# 调查依据

此文件保存本次改造的起点及可复查入口，不定义目标交互。调查截至2026-09-29；没有对竞品进行本机终端实测。

## 当前界面

[基准截图](assets/2026-09-29-tui-baseline.png)来自用户：顶部状态/容量，左侧对话约55%，右侧时间线及工具详情约45%，底部输入及帮助行。截图中的红框标记对话滚动条。

图片 SHA256：`D4CAD88C29BCD848BF897C1DEC79BBF7DB789B2E9227FA9A6BEA7BFA8517B2CF`。它是现状，不是目标效果图。已保存为本任务相对路径，不依赖原剪贴板目录。

## 本地静态分析结论

源码入口：[src/tui.rs](../src/tui.rs)。行号是调查时定位，后续改动以符号为准。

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

timeline初始化为空，只加入此次open的recovery_events。当前[界面契约](../docs/INTERFACE_CONTRACT.md)明确不持久Trace；正常结束后恢复没有修复动作，旧timeline为空属于既有能力边界。首次悬空调用恢复可产生未知结果/中断修复事件，二次恢复不重复修复，因此也可能为空。持久Call/Output不包含完整queued/admitted/started/finished观测序列，不能拼成原timeline并冒充重放。

离线检查已通过：

- `cargo test --offline --test m3_1_thread_recovery completed_thread_facts_are_rebuilt_for_a_fresh_session -- --exact`：1通过。
- `cargo test --offline --test m3_2_crash_recovery dangling_call_is_repaired_once_and_projected_as_unknown_output -- --exact`：1通过。

两项证明工具事实恢复和修复幂等，不是TUI文本渲染测试。源码入口：[展示投影](../src/thread_store/projection.rs)、[Agent恢复视图](../src/agent/mod.rs)、[TUI构造](../src/tui.rs)。

建议单独处理恢复展示：主对话不逐条堆正常工具摘要，保留问答、checkpoint、失败/中断/未知结果等必要语义，详细工具历史另设明确标注的入口；timeline空态解释旧Trace未保存。具体旧工具信息展示位置、是否增加真正跨会话Trace持久化仍待用户决定，暂不修改恢复协议、不删除持久事实。
