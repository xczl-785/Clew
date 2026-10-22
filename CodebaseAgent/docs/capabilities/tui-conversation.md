# tui-conversation

## Quick Read

- **id**: `tui-conversation`
- **name**: TUI 对话、输入交付与会话管理
- **summary**: 展示实时及恢复对话、工作过程与工具详情，协调 Queue/Steer 和 workspace 会话切换。
- **scope**: 对话投影、输入状态和本地管理外壳；模型接入弹窗与选择能力归 [model-services](model-services.md)。不生成运行时或持久化事实。
- **entry_points**: 无参数启动、`codebase-agent tui`、`cargo cba <repository-path>`、Enter/F7/Esc、会话命令
- **shared_with**: `agent-runtime`、`durable-thread-recovery`、`cli-views`、`model-services`
- **check_on_change**: 会话/渲染 CV-009；托管生命周期 CV-010；Queue/Steer CV-011；反馈归属见 Scoped UI feedback。
- **verification**: 原 M0.5、后续合并重提与结构治理的证据分阶段保留；完整回归已覆盖原先未运行的布局/输入测试，当前验收与最新执行范围见 [STATUS](../STATUS.md) 和文末验证边界。本次文档核对不重跑测试。

CV 编号沿用原 cli-views 的稳定引用，不重新编号。

## Entries

| Entry | Trigger | Evidence | Notes |
| --- | --- | --- | --- |
| `tui` | 用户需要在同一 Session 连续提问并实时观察运行 | `src/main.rs` — `CliArguments::parse`、`run_managed_tui`；`src/tui.rs` — `TerminalHost` | 对话、低敏感时间线和本地按需工具详情同屏展示 |
| `tui` 运行中 `Esc` | 用户请求取消当前 Turn | `src/tui.rs` — `EventReader`, `run_loop` | 输入读取独立于工具调用；Agent 决定停止点与终态 |
| `tui` 中 `Ctrl+C` | 用户退出 TUI | `src/tui.rs` — `TuiState::handle_key`, `run_loop` | 运行中的 Turn 不伪造取消终态；持久 Thread 在下次打开时按中断恢复 |
| 无参数启动 | 用户进入当前目录的托管会话外壳 | `src/main.rs` — `run_managed_tui`；`src/conversation_catalog.rs` | 空白退出不创建 Thread；本地命令列出、新建、切换或确认删除当前 workspace 会话 |

`EventReader` 的合成输入测试验证了 UI 主循环尚未消费事件时，取消信号已经送达；真实终端按键和 Provider 远端停止没有被这项测试宣称覆盖。

## Current Rules

### Scoped UI feedback

命令与普通输入按首个`/名称`词元区分：词元内部还有`/`时作为路径文本发送，例如`/D:/Program/project/file.md 请解释`和`/Users/example/project/src/main.rs`；不按盘符、扩展名或文件是否存在特判。原始输入以前导空格开始时明确按普通文本发送，包括` /models`；多行输入保持普通文本语义。正式命令和别名仍由现有命令表分发，未知命令提示只引用命令词元并保留完整草稿。行为边界见[输入契约](../contracts/INTERFACE_CONTRACT.md#input)。

**Evidence**: `src/tui.rs` — `slash_command_token`、`TuiState::handle_key`、`slash_paths_and_explicit_literal_input_submit_as_text`、`unknown_slash_command_reports_only_name_and_preserves_entire_draft`；既有`alias_completion_and_direct_submission_share_one_command`与`scoped_feedback_unknown_command_keeps_draft_and_clears_on_edit`覆盖别名及拒绝后编辑。上述测试已在本次TUI定向验证中运行通过；具体批次及安装结果见[STATUS](../STATUS.md)。

左下角通用文本已移除，右侧模型显示保留。会话读取、删除、恢复、重命名的失败与确认由会话弹窗承接；列表读取失败可 Ctrl+L 重试，长提示可 PgUp/PgDn 阅读，列表错误与操作告警同时保留。输入拒绝和未知命令保留草稿，长错误明确提示 F3 阅读全文；配置详情在配置管理、文件页及 F3 可查，普通配置变化不被当成发送阻断。运行中 F4 的限制说明贴在右侧模型位置，不新增模态页面，不改变 Esc 即时取消语义。成功切换模型或修改标题由界面状态体现；换模成功清除已失效的输入错误，恢复失败不恢复旧对话投影。

**Evidence**: `src/tui.rs` 的 `scoped_feedback_*` 11 个场景测试覆盖未知命令、会话失败刷新、恢复失败、并存配置条件、运行期模型拒绝、换模后错误清除、长提示全文入口、左侧空白与模型配色、非阻断配置详情、切换失败返回列表、读取失败与清理告警并存。该专项历史结果为 **194 passed / 0 failed / 4 ignored**，本地输出 `target/ui-feedback-final-tui.txt`；不作为当前全库结果，真实终端差异仍需独立体验。


### CV-009: TUI is a sequential Session projection

一个打开的 TUI 会话持有一个 Agent Session；托管外壳可在空闲时切换会话。同一 Session 不并发启动多个 Turn；运行中输入由 Queue/Steer 交付策略处理，见下文对应能力。Session 未因持久化失败停止时可继续提问。对话区显示问题、回答和稳定错误；内容按终端单元格宽度换行，超过可视区域时显示垂直滚动条，并把滚动位置约束在有效范围内。Conversation 是默认阅读视口：输入区保持焦点时，即使 Turn 正在运行，也无需切换焦点即可按实际视口高度翻页；首尾跳转全局可用。底部状态随新增内容跟随，向上阅读后保持位置。鼠标滚轮按指针所在区域滚动 Conversation、选择 Timeline 事件或滚动 Local detail。`Tab` 只在输入与 Timeline 事件选择之间切换。时间线显示低敏感 Trace，工具参数和有界 Output 默认折叠并只在本地按需展开。运行中 `Esc` 协作式取消当前 Turn；`Ctrl+C` 退出 TUI，不提交取消终态，持久 Thread 中的未完成 Turn 在下次打开时按中断恢复处理。`Ctrl+Q` 保留为空闲时退出。

#### 恢复与历史阅读

恢复持久 Thread 时，Conversation 使用 Thread store 的持久事实投影，显示旧 Session 消息、checkpoint 分割线、未交付助手消息、失败、取消、中断及未知工具结果。工具在主对话按持久Session/Turn进入过程组，诊断观察区保留；历史成功组收起，异常组展开，工具详情默认折叠，按 SessionId 与 CallId 配对并共享唯一存储；历史事实、本次恢复动作和当前实时事件分别标识，历史顺序来自Call持久记录及批次顺序，不冒充旧Trace重放或完成时序。主动阅读历史详情时，新事件不替换选择。展示不是 Model History；checkpoint 前消息和工具仍可供人查看，但不重新进入模型上下文。TUI不解析JSONL；主会话工具节点仅在用户展开后显示参数和有界输出，不展示checkpoint摘要正文。恢复时显示新的 Session 边界，Agent 使用当前 Model adapter 对重建后的模型请求重新估算 token，立即提供 Estimated 仪表。

Conversation 默认定位末尾；滚动条支持点击轨道和拖动滑块，松开鼠标左键结束拖动。布局按消息身份、内容版本及可用宽度缓存，单条消息在原位更新也使布局失效；未变化的历史消息复用渲染结果。阅读锚点指向原文位置，语法归一化文本按源事件范围定位，键盘及滚轮导航继续可用。

时间线逐项投影结构化事件的中文动作/结果摘要，保留实时、历史、恢复来源；按Unicode列宽省略次要字段，不合并事件、不改写既有Trace。已知工具使用中文名称；完整记录在选中详情中可滚动阅读，工具参数/输出优先展示。错误结果不会反向把对应早期排队/开始事件标为错误，停止等待不表示底层工作已退出。

#### 正文与终端呈现

回答中的带语言代码块使用内置syntect语法/主题着色，再沿用既有原文glyph与换行路径；未知/无语言及行内代码保持原配色。跨行语法状态限定在单个代码块，保留空行、缩进、连续背景与UTF-8原文锚点，不读取外部语法文件，不作用于用户输入、状态或工具正文。

Agent回答（含恢复回答）正文使用pulldown-cmark的Markdown投影：标题、段落、列表、引用、粗体/斜体/删除线、行内代码、代码块、链接与任务列表以终端样式显示；代码带语言标签、连续背景与结束标记，保留空行、缩进并软换行。表格按Unicode列宽对齐及Markdown对齐方向排列，列宽不足时按记录/字段展示；单元格内语法转可读文本，链接地址保留，生成行关联原始表格行位置。HTML与脚注保留可读原文；图片显示说明与地址，不读取资源。用户输入、错误、状态和工具详情不解析Markdown。内部显示预览与最终回答共用消息位置，支持原文快照更新、未交付标记和最终替换，已用离线场景验证；Custom Chat/Responses 与 SIWC 已接真实正文流，固定SDK接入也已接线（固定接入流式离线回归已通过）；预览不进入模型History、Thread或核心Trace。

多行输入超出显示高度时，在卡片底部显示可见行范围及总显示行数；草稿和光标编辑语义不变。会话弹窗分离标题与操作提示，标明当前/不可恢复记录，空列表提供返回提示；工具详情的身份、工具及参数/结果标题使用不同强调，错误结果标题使用错误色。验证：`tables_align_unicode_and_stack_without_losing_values_or_anchors`、`nested_table_keeps_links_and_empty_code_rows_keep_panel_background`、`overflowing_input_reports_visible_rows_without_changing_draft`及既有会话/详情/历史阅读测试。

TUI投影最近一次`ContextTokensMeasured`：单行header居中显示当前token、输入容量与百分比，窄屏缩短；F3提供自动压缩阈值、`estimated/hybrid`来源及详细提示。压缩生命周期事件改变接近阈值、压缩中、失败或压缩后新估算的展示状态，`/new`创建空白会话。TUI不访问History重新计量，也不拥有压缩决策。

问题输入框以终端显示列而不是 Unicode 字符数量定位光标；中文等宽字符按实际列宽计算。输入长于可见区域时保留能够完整容纳的末尾字符，避免光标与正在输入的位置分离或落入右边框。

界面使用固定中性深色底色、独立面板层及左右留白的输入卡片；正常高度在右侧模型信息与输入框之间留一行空白，低于16行的窗口压缩此间隔；观察标题/底部操作提示保持紧凑，观察栏竖线只覆盖内容区域。帮助区在普通高度分配三行并上下留白，短窗口降为两行或一行，按宽度选择完整快捷键提示。程序只绘制终端字符网格，宿主 padding 与配色由终端管理。验证：`shell_blends_with_observed_host_gutter_and_footer_has_vertical_space`、`help_spacing_and_complete_key_hints_adapt_to_size_and_state`、`observation_and_status_labels_have_room_at_panel_edges`。

**Evidence**:
- implementation: `src/tui.rs` — `run_loop`, `TuiState::new`, `TuiState::handle_key`, `TuiState::observe`, `draw_body`; `src/thread_store/projection.rs` — `project_display_history`; `src/agent/mod.rs` — `Agent::restored_session_view`
- recovery display tests: `tests/recovery_tool_display.rs` — `scoped_tool_facts_survive_checkpoint_partial_results_and_repeated_recovery`, `undelivered_answer_and_cancelled_turn_remain_explicit`; `src/tui.rs` — `restored_normal_tool_summaries_do_not_clutter_conversation`, `recovered_tool_details_are_scoped_collapsed_and_stable_during_live_activity`, `restored_view_preserves_exception_markers_and_hides_bodies_until_expanded`
- streaming implementation/tests: `src/tui/content_channel.rs`、`src/tui/content_tests.rs`；`src/model/{configured_wire_tests,responses_wire_tests}.rs` 与 `src/model/siwc/tests.rs` 的 gated HTTP 测试证明 terminal 前可见；`crates/responses-protocol/tests/content_preview.rs` 验证公共解析状态的有序投影与排除规则。
- markdown implementation/tests: `src/tui/conversation.rs` — `Conversation::replace_body`; `src/tui/markdown.rs` — `render`, `semantic_styles_code_indent_links_and_nested_lists_are_readable`, `unsupported_tables_html_and_footnotes_keep_visible_source`, `arbitrary_utf8_snapshot_prefixes_are_bounded_and_source_backed`; `src/tui.rs` — `same_message_content_growth_invalidates_layout_without_appending_an_entry`, `snapshot_updates_finalize_in_one_slot_and_match_one_shot_rendering`, `markdown_reflow_and_active_updates_preserve_historical_reading_anchor`, `only_answer_bodies_use_markdown_including_restored_answers`, `display_preview_stops_on_cancel_without_becoming_a_delivered_answer`, `successful_turn_replaces_preview_with_authoritative_final_text_once`
- syntax implementation/tests: `src/tui/markdown.rs` — `highlight_code`, `fenced_code_highlights_tokens_and_keeps_multiline_parser_state`, `common_fence_languages_highlight_without_leaking_state_between_blocks`, `highlighted_nested_code_preserves_unicode_wrapping_background_and_anchors`, `unknown_and_unspecified_code_keep_plain_color_and_inline_code_is_plain`
- timeline implementation/tests: `src/tui/timeline.rs` — `summarize`, `display`, `narrow_rows_keep_source_and_uncertain_result_before_tool_name`, `output_error_does_not_rewrite_prior_start_event`, `unicode_crop_respects_terminal_columns_and_one_row`, `model_failure_and_cancellation_are_distinct_facts`
- tests: `src/tui.rs` — `esc_signals_cancellation_without_waiting_for_the_ui_loop`, `ctrl_c_exits_tui_even_during_a_turn_but_esc_does_not`, `input_submits_only_when_idle_and_ctrl_q_exits_only_when_idle`, `conversation_scroll_is_available_without_leaving_input`, `conversation_navigation_remains_available_while_a_turn_runs`, `conversation_scroll_follows_new_content_until_the_user_scrolls_up`, `tab_only_switches_between_input_and_timeline`, `mouse_wheel_scrolls_the_region_under_the_pointer`, `tool_body_stays_collapsed_until_the_selected_trace_is_expanded`, `long_detail_uses_prewrapped_dimensions_and_opens_at_top`, `recovery_events_are_visible_before_new_turn_events`, `conversation_scrollbar_appears_only_when_wrapped_content_overflows`, `conversation_draws_a_scrollbar_thumb_only_for_overflowing_content`, `conversation_scrollbar_can_be_clicked_and_dragged`, `input_cursor_uses_terminal_columns_and_keeps_a_complete_visible_suffix`, `context_gauge_tracks_measurement_warning_and_compaction_states`; `tests/history_display_scale.rs` — `five_hundred_turns_and_repeated_checkpoints_restore_as_one_timeline`

#### 工作过程与消息流

活动交互：一轮一个过程组，调用节点消费真实事件；已接受但未启动就被取消/拒绝的调用仍有名称和参数。工具详情独立展开，正常完成按阅读/手动保护决定收组，异常摘要保留；F6进入/退出活动焦点，↑↓选节点，←→展开/收起，Enter切换，鼠标摘要点击走相同身份。Esc取消与F4模型选择保持原义。正在思考、重试、整理上下文、处理结果和停止反馈进入过程区域，左下角通用状态文本移除，右侧保留当前模型；操作反馈回到所属界面。正文预览出现后显示“正在生成回答”，替换思考等待尾行；重试/工具响应清除候选，失败或取消保留 Audit，最终权威回答原位交付。明确 commentary/reasoning 不进入最终回答预览：commentary 走独立过程预览，reasoning 不向用户显示；晚到 phase 可清空此前未知类别候选；固定SDK接入复用同一正文预览生命周期，相关离线流式回归已通过，真实服务覆盖范围见[模型协议能力](model-protocols.md)。

**活动证据**：`src/tui/activity_tests.rs`的`real_tool_events_update_one_group_and_successful_finish_closes_it`、`mouse_and_keyboard_share_node_identity_and_manual_choice_survives_finish`、`node_source_anchor_survives_other_expansion_resize_and_collapses_to_summary`、`restored_turn_scope_keeps_duplicate_call_ids_and_checkpoint_without_running_state`；`tests/m4_0_live_observation.rs::accepted_batch_details_precede_skipped_tools_and_are_published_once`。活动显示已获用户体验反馈验收；这些确定性技术证据不覆盖所有宿主终端差异。

过程回复在同一工作组中展示：Responses 明确 commentary 在生成期间逐步更新，完整响应接受并提交后由 `AssistantProcessMessageCommitted` 原位确认，重复消息身份去重；Chat 未明确用途时沿用整段提交显示。整组折叠同时隐藏过程正文和工具，单工具详情保持独立，手动折叠不因新增正文解除。最终回答仍在组外，没有工具的过程组也可查看。恢复使用同一身份和 Session/Turn 分组，取消、失败和中断不撤回已确认正文。过程预览与最终候选分别合并，工具出现不撤回已明确的过程正文；重试删除本尝试未确认预览，失败/取消保留本次 Audit，迟到快照不复活。此通路不展示 reasoning，也不把预览写入 History。

过程回复证据：`src/tui/activity_tests.rs` 的 `process_replies_share_manual_fold_and_keep_tool_detail_independent`、`restored_process_replies_keep_turn_order_and_survive_cancel_failure_and_interrupt`、`process_reply_source_anchor_survives_tools_new_messages_and_resize`，以及 `process_reply_is_readable_inside_work_group_before_tool_and_final_answer` 和 `process_reply_without_tools_and_final_answer_have_separate_display_lifetimes`。当前集成验证与体验边界见 STATUS。

流式证据：`src/tui/content_tests.rs` — `process_channel_coalesces_all_messages_and_flushes_before_acceptance`、`process_stream_updates_in_place_promotes_and_preserves_manual_fold`、`process_stream_retry_discards_attempt_and_failure_keeps_audit_without_late_revival`；`tests/process_stream.rs` 验证执行尝试身份、提交映射与取消边界。源消息身份到正式身份由模型投影提供，UI 不靠正文配对。

#### 耗时展示

成功耗时使用独立灰色中文尾注，只附到本 Turn 最后一条最终回答；恢复缺少值时省略，零值仍显示不足一秒，不改变正文。实现：`src/tui/elapsed.rs`、`conversation::Conversation::set_elapsed`；证据：`elapsed_footer_is_muted_metadata_and_invalidates_layout`、`recovered_elapsed_belongs_only_to_last_successful_answer_and_missing_stays_absent` 及该模块实时成功/失败/取消测试。计时来源见 `agent-runtime` 的 AR-001。


### CV-010: Managed conversations remain outside the workspace

在工程目录中，日常托管 TUI 可通过 `cargo cba <repository-path>` 启动；项目内 `.cargo/config.toml` 将其直接映射到 `cargo run -- --repo <repository-path>`，不改变 CLI 语义或系统环境。

生产执行预算来自实际选中的模型 profile，不存在统一的 1M/64K/800K 默认。`--debug-compact` 是仅作用于当前进程的验收开关，将窗口、输出预留与压缩阈值分别限制到原值与 64K/4K/50K 的较小者（`main::execution_limits_for_model`）；关闭方式是省略该参数，不读取或持久化环境状态。示例：`cargo cba <repository-path> --debug-compact`。

无参数启动规范化当前目录并显示空白 TUI；模型按显式profile→显式默认→最后有效工作选择恢复。顶部单行容量居中、右侧独立模型名称/思考、完整身份F3；`header_is_one_row_with_centered_capacity_and_right_model_reasoning`及既有TestBackend导出覆盖布局与点击坐标。会话目录位于平台应用数据目录并按 workspace 隔离；首个普通问题前不创建 Thread。会话列表显示手动标题、自动生成标题或首条非空原始用户消息，附当前/不可恢复状态、会话ID及基于JSONL修改时间的最近活动时间；时间不可用时安全降级，不影响列表与恢复。会话列表命令和新建命令只在本地处理；F4或`/models`为日常模型/思考选择，`/configure`为SDK/Custom分类的Provider配置入口，细节由[模型服务能力](model-services.md)拥有；输入 `/` 时按前缀筛选候选，方向键选择且确认候选只填入命令。切换销毁旧 Agent 后用新 Session 恢复目标 Thread；删除连续两次Ctrl+D确认；当前空闲会话允许删除，后台转保留模型的空白态、前台列表保持打开，选中候选不自动加载，运行中、工具取消后尚未退出或其他进程持锁时拒绝。列表默认聚焦搜索，按标题和原始用户提问过滤，支持鼠标选择、删除后相邻落点及失败后重新确认；空白态重复/new不创建记录，/clear沿用/new。Ctrl+R手动改名，Enter保存、Esc取消，空值恢复默认；元数据独立持久化，不改变事实、活动排序或后台会话。保存保持搜索和列表；失败保留草稿。应用级TerminalHost跨空白态和Agent态保持终端，首次提交和内部切换不重入备用屏幕。完整交互规则归[界面契约](../contracts/INTERFACE_CONTRACT.md)。

**Evidence**:
- implementation: `src/main.rs` — `run_managed_tui`; `src/conversation_catalog.rs`; `src/tui.rs` — `run_blank`, `refresh_sessions`, `TuiState::handle_session_key`；`src/tui/session_picker.rs` — `SessionPopup::handle_key`、`filter`；`src/tui/rendering.rs` — `draw`
- command presentation: `src/tui.rs` — `TuiState::slash_suggestions`；`src/tui/rendering.rs` — `draw_slash_suggestions`；`src/tui.rs` — `slash_menu_resolves_aliases_to_canonical_commands_and_chinese_guidance`。候选按正式命令去重，别名前缀命中正式命令并提示别名，补全使用正式命令，完整别名可直接执行同一动作；中文用途按宽度使用单行或双行展示，确认只填入命令。
- tests: `tests/conversation_catalog.rs`; `src/main.rs` — `no_arguments_selects_managed_tui_for_the_current_directory`, `debug_compaction_profile_is_explicit_and_works_with_managed_tui`; `src/tui.rs` — `session_activity_is_rendered_relatively_and_degrades_when_unknown`, `session_and_new_slash_commands_are_local_actions`, `slash_completion_filters_navigates_and_fills_before_execution`, `slash_completion_is_drawn_above_the_input`, `session_popup_switches_and_requires_two_delete_keys`, `session_popup_refuses_to_delete_the_running_current_thread`

- automatic title: `src/conversation_title.rs` — `TitleTasks`、`generate`、`eligible`及6项离线测试；`tests/conversation_catalog.rs` — `generated_titles_are_once_only_and_manual_reset_rejects_late_results`、`generated_title_cannot_revive_deleted_thread_or_override_legacy_manual_title`。首个成功回合触发、后台失败回退、手动决定优先及调用边界归[界面契约](../contracts/INTERFACE_CONTRACT.md)。
- session regressions: `tests/conversation_catalog.rs` — `custom_titles_are_independent_of_history_and_survive_reopening`, `rename_failure_retains_history_and_cleanup_failure_still_reports_deleted`, `duplicate_titles_do_not_merge_identity_or_reorder_sessions`, `catalog_user_text_survives_compaction_without_changing_records`；`src/tui.rs` — `session_rename_is_modal_and_preserves_search_on_cancel`, `session_rename_save_failure_keeps_the_editor_for_retry`, `session_rename_allows_reset_and_refresh_selects_matching_neighbor`, `deleting_current_keeps_filtered_candidates_over_a_fresh_blank_background`, `deleting_last_candidate_keeps_empty_list_and_query`。既有会话交互已获用户验收；这些测试的阶段执行记录及终端体验边界见文末验证记录。


### CV-011: Queue/Steer client projection and serial delivery

队列增长只占用输入框上方的对话空间；模型信息始终贴住输入框，宽窗口分列、窄窗口或模型操作提示时分行，不悬浮遮盖正文。证据：`src/tui/rendering.rs::draw`；`src/tui/steering_tests.rs::queue_growth_keeps_model_anchored_to_composer_in_wide_and_narrow_layouts`。其原阶段未运行限制已由后续完整回归补齐，阶段证据见文末；真实终端体验与自动化验证分开。

工作节点保留稳定身份和显示段归属；迟到工具结果及过程确认更新原节点，重试删除预览不改变后段身份。各段共享折叠，用户消息和最终回答始终在组外；当前采样的过程内容位于最终回答预览之前。实时和恢复按相同消息边界分段，旧日志不补造执行时序。证据：timeline_segment_tests.rs 的 steer_segments_share_disclosure_and_keep_late_tool_output_in_its_original_slot、commentary_precedes_existing_final_preview_and_committed_answer_is_a_boundary、preview_reconciliation_and_retry_preserve_later_segment_node_identity、restored_segments_match_live_durable_message_order_and_share_final_outcome。

空闲普通发送与 Queue 直接启动，用户消息立即显示为提交中，记录回执原位确认；托管首问创建前后保留同一输入身份。启动期间再次输入排到下一 Turn；启动失败在原消息标明未交付，支持 Ctrl+U 取回。证据：steering_tests.rs 的 starting_inputs_queue_and_failure_keeps_one_recoverable_user_message、idle_queue_and_managed_handoff_use_the_same_start_identity，以及 content_tests.rs 的真实运行时回执测试。交付和验证状态见 STATUS。

正常 TUI 入口支持运行中编辑、Enter Steer、F7 Queue，待发内容在输入框上方独立显示，无待发项时不留空白，不进入正式对话；按提交身份消费记录回执，重复回执不重复展示，同文不同身份保留独立消息。已提交回答不被后续预览覆盖；同 Turn 多条输入在实时和恢复中保持一个逻辑活动组，工作显示按用户输入和已提交回答分段，所有段共享折叠及终态。`pending_content_renders_by_composer_without_becoming_conversation` 同时验证待确认和 Queue 所在行位于输入框之外、上方。

客户端在 NoActiveTurn 后保留身份转串行 start，Mismatch 按 actual 最多重试一次，不可 Steer 则保留拒绝项。Queue 只在正常终态和允许提交时逐条启动不同 Turn；普通取消/失败按顺序恢复 Queue 到原草稿之前。实现位于 `tui/pending_inputs.rs`、`tui/steering.rs` 和 `tui.rs::run_loop`，证据位于 `steering_tests.rs`、`steering_integration_tests.rs`、`pending_inputs.rs` 单元测试及 `content_tests.rs` 的回执测试。

取消完成时，先处理记录回执，剩余多个未确认普通 Steer 按顺序换行合并成一次新提交，单条保留身份；客户端保留合并来源身份关联，成功后不留下原待确认项。Queue 不参与合并，初始 start 或拒绝项不自动重发，全部确认后不启动空 Turn。合并启动失败或再次取消后完整文本可用 Ctrl+U 恢复。证据：`steering_integration_tests.rs` 的 `cancelled_turn_merges_unrecorded_steers_into_one_replacement_turn`、单条取消重提及迟到回执测试，`steering_tests.rs` 的 `merged_steer_start_failure_or_second_cancel_preserves_text_without_restarting`，以及 `pending_inputs.rs` 的部分确认与合并来源去重测试；产品体验与理解复核状态以 [STATUS](../STATUS.md) 为准。


规模性能可通过[性能基准指南](../guides/tui-performance.md)复跑；该测量不宣称已完成布局虚拟化，也不替代真实终端体验。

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

`d23202b` 的 713 通过和 `8f238dc` 的 26 项定向测试属于 [M0.5 阶段证据](../archive/2026-10-21-steer-delivery-and-experience.md)，不代表当前最后完整回归。后续[架构治理回归](../archive/2026-10-21-architecture-governance-delivery.md)已覆盖此前 F7、队列布局和光标相关测试；最新完整回归、后续定向验证和用户体验状态由 [STATUS](../STATUS.md)维护。忽略项不算通过，字符网格/合成输入测试不替代真实终端体验。早期环境受限测试和独立 UI 任务的证据边界仍按[原收束记录](../archive/2026-10-16-conversation-and-model-closure.md)及各自任务入口保留。
