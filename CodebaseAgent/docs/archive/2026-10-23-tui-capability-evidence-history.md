# TUI 能力证据历史快照

保存2026-10-23整理前的执行批次、诊断演进、验收表述及证据上下文。下文含已更名或退役的测试与阶段性状态，不作为当前能力或验证结果。当前入口见[能力正文](../capabilities/tui-conversation.md)与[证据定位](../capabilities/evidence/tui-conversation.md)。本次整理未重新执行测试或确认历史验收。

## 正文原验证说明

- **verification**: 原 M0.5、后续合并重提与结构治理的证据分阶段保留；按需刷新、光标及代码块边界通过271项TUI回归，真实渲染与设计并排展示；当前体验验收与执行范围见 [STATUS](../STATUS.md) 和文末验证边界。


`d23202b` 的 713 通过和 `8f238dc` 的 26 项定向测试属于 [M0.5 阶段证据](../archive/2026-10-21-steer-delivery-and-experience.md)，不代表当前最后完整回归。后续[架构治理回归](../archive/2026-10-21-architecture-governance-delivery.md)已覆盖此前 F7、队列布局和光标相关测试；最新完整回归、后续定向验证和用户体验状态由 [STATUS](../STATUS.md)维护。忽略项不算通过，字符网格/合成输入测试不替代真实终端体验。早期环境受限测试和独立 UI 任务的证据边界仍按[原收束记录](../archive/2026-10-16-conversation-and-model-closure.md)及各自任务入口保留。


## 原证据页历史摘录

以下按原章节保留执行及演进叙述，不复制纯稳定实现/测试清单；旧测试名称仅保留作历史追溯。



## 路径与命令分发

**Evidence**: `src/tui.rs` — `slash_command_token`、`TuiState::handle_key`、`slash_paths_and_explicit_literal_input_submit_as_text`、`unknown_slash_command_reports_only_name_and_preserves_entire_draft`；既有`alias_completion_and_direct_submission_share_one_command`与`scoped_feedback_unknown_command_keeps_draft_and_clears_on_edit`覆盖别名及拒绝后编辑。上述测试在路径输入修复时的TUI定向验证中运行通过；具体批次及安装结果见[交付记录](./2026-10-22-subagent-delivery.md)。

## 消息呈现

本次背景留白验证：262项TUI测试通过、9项默认忽略（含两项显式诊断探针），用户原文锚点在状态转换和宽高变化下保持。真实宿主的视觉密度仍由用户验收。

工具字重/颜色校准已实施：工具名称、对象及状态说明采用普通字重正文色，仅状态标记着色；详情继续弱化。`tool_states_have_distinct_shapes_and_muted_details`新增三语八状态的摘要文字颜色与非粗体断言；`expanded_wait_is_single_and_tool_spans_preserve_chinese_offsets`验证名称字重和成功标记。自然字形对比页按已确认规则与更新后的生产缓冲核对，展示字号不改变实际终端字号。

用户截图反馈后的组标题调整：`group_title_is_neutral_and_contains_only_disclosure_and_count`覆盖三语、五种组结局及展开/折叠；标题仅保留箭头、过程名称与计数，中性颜色不随失败变化。三语标题参数和无用后缀资源同步清理，节点失败详情与运行状态仍保留。

2026-10-23：261项TUI测试通过、7项默认忽略；另显式运行`export_conversation_design`。关键测试包括`normal_messages_start_with_body_and_preserve_source_blank_lines`、`message_decoration_wraps_before_painting_and_retains_delivery_states`、`user_background_covers_only_message_rows_and_elapsed_touches_answer`、`tool_indentation_preserves_source_and_running_dot_across_widths`、`tool_detail_indentation_is_outside_source_bytes`；既有流式状态、三语、源锚点、折叠、鼠标和恢复回归共同通过。

`tool_group_and_answer_have_a_separate_visual_boundary`验证展开/折叠工具组与回答保留独立分隔；分隔使用非摘要字段，不触发节点点击。设计与真实字符缓冲的[并排对照](../assets/conversation-design/comparison.html)覆盖9种场景与两种宽度，含超长用户消息、工具折叠/详情/失败和非正常交付状态。HTML与SVG字体观感不能代替原生终端验收，当前反馈归[STATUS](../STATUS.md)。

## 真实终端反馈诊断

前序诊断（`ac1605d`）复现了两个问题：无工具结束组自身0行却额外插入一行分隔；20个无内容变化的绘制帧仍发出20次Hide/Show。用户随后授权修复，间距探针转为`src/tui/presentation_regression_tests.rs`中的常规回归，使用本地假模型，无网络请求；旧光标重放探针退役，由真实Crossterm输出回归接替。

- **消息间隔修复**：`update_conversation_viewport`只在下一可见块出现时插入上一可见块的分隔。`completed_empty_group_does_not_add_message_spacing`走`begin_turn → Agent.run_turn → finish_turn`，与直接消息对照均只有一行未着色分隔。`invisible_entries_do_not_create_leading_trailing_or_duplicate_separators`覆盖首尾、连续空组、缓存命中及重排，空条目保留缓存槽位与事实身份，不占显示行，分隔归实际前一可见块。
- **光标修复**：按本地Codex源码对照完善：同步输出事务保留，但非空差异先隐藏，绘制后定位再显示；空差异且位置未变不发送Hide/Show/Move。主运行循环和无模型外壳仅在输入、观察、可见动画和后台实际变化时请求绘制；活动动画仍为50ms，配置检查仍为750ms。首次运行与结束显式请求帧。`configuration_poll_requests_redraw_only_on_a_change`验证连续无变更不请求绘制，文件损坏及恢复均请求一次更新；无控制器不请求更新。

自动化覆盖应用层命令与状态，不等于对宿主终端闪烁周期的录像测量。同步输出和非空差异前隐藏共同保护绘制；仍需在同一宿主分别确认空闲的原生亮暗节奏、持续输出、输出中输入、输出结束及弹窗切换，不能以光标命令数越少越好作为验收标准。

修复验证：271项TUI测试通过、7项默认忽略；显式真实渲染导出1项通过，20组对照产物重新生成，两页浏览核对通过。历史诊断保存在`ac1605d`，不再把已退役绘制路径作为当前测试入口。

代码块底部边界：`markdown::logical_lines`在关闭行完成后才清除fill，使`└`与标签、代码共用连续背景。`code_block_closing_row_shares_background_without_leaking_into_following_text`以截图中的两条bash命令覆盖100/40列真实绘制，验证首行与续行起点一致、关闭行背景完整、后续普通正文不染色、原文及字节锚点保持。

## 第二轮视觉调整

后续普通问答与工具详情呈现已调整，见[消息呈现](#消息呈现)；本节保留前序阶段证据。

新增`role_header_touches_body_without_removing_source_blank_lines`、`language_panel_sizes_to_content_and_clicks_only_visible_options`、`language_panel_keeps_selection_and_scrollable_errors_in_low_windows`；扩展`expanded_wait_is_single_and_tool_spans_preserve_chinese_offsets`验证三语状态缩进及源字节定位。旧角色间距测试同步更新预期，阅读锚点、活动点击、草稿及Esc生命周期回归继续通过。

2026-10-23：253项TUI回归通过、6项默认忽略；另显式样例导出1项通过、14组实现画面生成、8组设计核对通过。极窄窗口名称可见及长错误末尾逐行滚动断言通过；集中复核问题已修复，本机已构建安装。见[交付记录](./2026-10-23-tui-visual-delivery.md)。真实终端观感待用户反馈。

## 共享几何

后续样式变化见[第二轮视觉调整](#第二轮视觉调整)；本节保留结构整理时的行为保持证据。

新增`input_editing_tracks_drawn_wrap_width_after_resize_and_edge_focus`验证中文列宽、缩放后上下移动与实际绘制光标一致、输入边缘点击只恢复焦点、小窗口清理命中区；`conversation_content_geometry_matches_wrapping_and_drawing_at_an_offset`验证非零原点正文换行、可视高度和绘制边界。既有`wrapped_activity_summary_click_uses_content_padding_and_f6_hint`、Unicode锚点、滚动条、多行输入及三语帮助间距回归共同保护跨区域行为。

2026-10-23执行：250项TUI测试通过、6项默认忽略；显式运行样例导出另1项通过。与`c8d8af3`版本重新导出的11组JSON完整比较，字符、前背景色、粗体、文本行和区域几何一致；构建安装成功。范围与复现方式见[交付记录](./2026-10-23-tui-geometry-delivery.md)。不宣称所有真实终端或新视觉样式已验收。

## 活动组交互

**活动证据**：`src/tui/activity_tests.rs`的`real_tool_events_update_one_group_and_successful_finish_closes_it`、`mouse_and_keyboard_share_node_identity_and_manual_choice_survives_finish`、`node_source_anchor_survives_other_expansion_resize_and_collapses_to_summary`、`restored_turn_scope_keeps_duplicate_call_ids_and_checkpoint_without_running_state`；`tests/m4_0_live_observation.rs::accepted_batch_details_precede_skipped_tools_and_are_published_once`。活动显示已获用户体验反馈验收；这些确定性技术证据不覆盖所有宿主终端差异。

## 队列布局

证据：`src/tui/rendering.rs::draw`；`src/tui/steering_tests.rs::queue_growth_keeps_model_anchored_to_composer_in_wide_and_narrow_layouts`。其原阶段未运行限制已由后续完整回归补齐，阶段证据见[正文验证边界](../capabilities/tui-conversation.md#verification-limits-and-history)；真实终端体验与自动化验证分开。

### 会话目录补充回归

- session regressions: `tests/conversation_catalog.rs` — `custom_titles_are_independent_of_history_and_survive_reopening`, `rename_failure_retains_history_and_cleanup_failure_still_reports_deleted`, `duplicate_titles_do_not_merge_identity_or_reorder_sessions`, `catalog_user_text_survives_compaction_without_changing_records`；`src/tui.rs` — `session_rename_is_modal_and_preserves_search_on_cancel`, `session_rename_save_failure_keeps_the_editor_for_retry`, `session_rename_allows_reset_and_refresh_selects_matching_neighbor`, `deleting_current_keeps_filtered_candidates_over_a_fresh_blank_background`, `deleting_last_candidate_keeps_empty_list_and_query`。既有会话交互已获用户验收；这些测试的阶段执行记录及终端体验边界见[正文验证边界](../capabilities/tui-conversation.md#verification-limits-and-history)。
