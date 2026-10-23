# tui-conversation 实现与回归定位

本页供修改后的证据定位与回归选择使用，按[能力正文](../tui-conversation.md)的稳定规则分组；当前行为与影响面由正文拥有。本页保留既有测试名称、执行记录及其限制，列出测试不表示本次已运行。涉及真实服务或终端的验证范围仍按原记录判断。

## 路径与命令分发

对应规则：Scoped UI feedback

**Evidence**: `src/tui.rs` — `slash_command_token`、`TuiState::handle_key`、`slash_paths_and_explicit_literal_input_submit_as_text`、`unknown_slash_command_reports_only_name_and_preserves_entire_draft`；既有`alias_completion_and_direct_submission_share_one_command`与`scoped_feedback_unknown_command_keeps_draft_and_clears_on_edit`覆盖别名及拒绝后编辑。上述测试在路径输入修复时的TUI定向验证中运行通过；具体批次及安装结果见[交付记录](../../archive/2026-10-22-subagent-delivery.md)。

## 操作反馈与历史验证

对应规则：Scoped UI feedback

**Evidence**: `src/tui.rs` 的 `scoped_feedback_*` 11 个场景测试覆盖未知命令、会话失败刷新、恢复失败、并存配置条件、运行期模型拒绝、换模后错误清除、长提示全文入口、左侧空白与模型配色、非阻断配置详情、切换失败返回列表、读取失败与清理告警并存。该专项历史结果为 **194 passed / 0 failed / 4 ignored**，本地输出 `target/ui-feedback-final-tui.txt`；不作为当前全库结果，真实终端差异仍需独立体验。

## 表格、输入溢出和详情

对应规则：CV-009: TUI is a sequential Session projection

验证：`tables_align_unicode_and_stack_without_losing_values_or_anchors`、`nested_table_keeps_links_and_empty_code_rows_keep_panel_background`、`overflowing_input_reports_visible_rows_without_changing_draft`及既有会话/详情/历史阅读测试。

## 终端布局与帮助

对应规则：CV-009: TUI is a sequential Session projection

验证：`shell_blends_with_observed_host_gutter_and_footer_has_vertical_space`、`help_spacing_and_complete_key_hints_adapt_to_size_and_state`、`observation_and_status_labels_have_room_at_panel_edges`。

## 消息呈现

用户背景内边距由`message_lines_localized`生成上下各一行装饰，源文本与正文源字节位置保持不变；顶部装饰使用起始锚点，底部不早于源末尾及已有附注位置，首行身份标记仍属于正文。`normal_messages_preserve_source_blank_lines_inside_user_padding`覆盖三语及正文自身空行，原`normal_messages_start_with_body_and_preserve_source_blank_lines`测试随此规则更名；背景绘制、交付状态与缩放锚点沿用相关回归。

本次背景留白验证：262项TUI测试通过、9项默认忽略（含两项显式诊断探针），用户原文锚点在状态转换和宽高变化下保持。真实宿主的视觉密度仍由用户验收。

交付状态说明简化：`delivery_headers_are_plain_metadata_with_only_undelivered_highlighted`覆盖三语、用户/助手、四种非正常交付状态及4/8/80列；验证普通字重、原文锚点、Ctrl+U提示、只强调未交付限定词和Delivered无状态行。三语旧role参数文案改为独立delivery文案，渲染仅为已生成的产品说明应用颜色，不改写消息原文。

工具字重/颜色校准已实施：工具名称、对象及状态说明采用普通字重正文色，仅状态标记着色；详情继续弱化。`tool_states_have_distinct_shapes_and_muted_details`新增三语八状态的摘要文字颜色与非粗体断言；`expanded_wait_is_single_and_tool_spans_preserve_chinese_offsets`验证名称字重和成功标记。自然字形对比页按已确认规则与更新后的生产缓冲核对，展示字号不改变实际终端字号。

工具状态符号与详情灰度：`ToolStatus::marker/marker_color/label`统一拥有八状态呈现，`tool_states_have_distinct_shapes_and_muted_details`覆盖三语符号、状态文字与详情弱化色；`tool_indentation_preserves_source_and_running_dot_across_widths`扩展为七种字形、六种宽度及路径内伪标记，证明状态标记定位与源位置不依赖具体字形。运行动画、恢复Unknown和工具折叠回归沿用；工具状态对比提供彩色/灰度两种观察方式。

用户截图反馈后的组标题调整：`group_title_is_neutral_and_contains_only_disclosure_and_count`覆盖三语、五种组结局及展开/折叠；标题仅保留箭头、过程名称与计数，中性颜色不随失败变化。三语标题参数和无用后缀资源同步清理，节点失败详情与运行状态仍保留。

实现：`rendering::message_lines_localized`按正文可用列宽生成消息，`conversation_display_line`应用首行/续行装饰，`draw_body`填充用户消息背景；`elapsed::append_footer`不再插入合成空白；`activity::indented_rows`保留工具摘要与详情源位置并增加视觉缩进。

2026-10-23：261项TUI测试通过、7项默认忽略；另显式运行`export_conversation_design`。关键测试包括`normal_messages_start_with_body_and_preserve_source_blank_lines`、`message_decoration_wraps_before_painting_and_retains_delivery_states`、`user_background_covers_only_message_rows_and_elapsed_touches_answer`、`tool_indentation_preserves_source_and_running_dot_across_widths`、`tool_detail_indentation_is_outside_source_bytes`；既有流式状态、三语、源锚点、折叠、鼠标和恢复回归共同通过。

`tool_group_and_answer_have_a_separate_visual_boundary`验证展开/折叠工具组与回答保留独立分隔；分隔使用非摘要字段，不触发节点点击。设计与真实字符缓冲的[并排对照](../../assets/conversation-design/comparison.html)覆盖9种场景与两种宽度，含超长用户消息、工具折叠/详情/失败和非正常交付状态。HTML与SVG字体观感不能代替原生终端验收，当前反馈归[STATUS](../../STATUS.md)。

## 真实终端反馈诊断

前序诊断（`ac1605d`）复现了两个问题：无工具结束组自身0行却额外插入一行分隔；20个无内容变化的绘制帧仍发出20次Hide/Show。用户随后授权修复，间距探针转为`src/tui/presentation_regression_tests.rs`中的常规回归，使用本地假模型，无网络请求；旧光标重放探针退役，由真实Crossterm输出回归接替。

- **消息间隔修复**：`update_conversation_viewport`只在下一可见块出现时插入上一可见块的分隔。`completed_empty_group_does_not_add_message_spacing`走`begin_turn → Agent.run_turn → finish_turn`，与直接消息对照均只有一行未着色分隔。`invisible_entries_do_not_create_leading_trailing_or_duplicate_separators`覆盖首尾、连续空组、缓存命中及重排，空条目保留缓存槽位与事实身份，不占显示行，分隔归实际前一可见块。
- **光标修复**：按本地Codex源码对照完善：同步输出事务保留，但非空差异先隐藏，绘制后定位再显示；空差异且位置未变不发送Hide/Show/Move。主运行循环和无模型外壳仅在输入、观察、可见动画和后台实际变化时请求绘制；活动动画仍为50ms，配置检查仍为750ms。首次运行与结束显式请求帧。`configuration_poll_requests_redraw_only_on_a_change`验证连续无变更不请求绘制，文件损坏及恢复均请求一次更新；无控制器不请求更新。

真实Crossterm输出回归分别覆盖：20动态帧各自Hide→绘制→Move→Show→End，随后20静态同位置帧只有同步Begin/End而没有光标命令；仅移动光标时只发Move，无编辑器时维持隐藏；未知原始写入、清屏、追加及I/O失败使缓存失效。故障注入验证同步事务开始、绘制和结束写入失败的清理与错误传播；既有定位、放弃帧和退出恢复测试保留。上一轮动态帧不隐藏的实现保存在`2f444df`，不再作为当前行为。

自动化覆盖应用层命令与状态，不等于对宿主终端闪烁周期的录像测量。同步输出和非空差异前隐藏共同保护绘制；仍需在同一宿主分别确认空闲的原生亮暗节奏、持续输出、输出中输入、输出结束及弹窗切换，不能以光标命令数越少越好作为验收标准。

修复验证：271项TUI测试通过、7项默认忽略；显式真实渲染导出1项通过，20组对照产物重新生成，两页浏览核对通过。历史诊断保存在`ac1605d`，不再把已退役绘制路径作为当前测试入口。

代码块底部边界：`markdown::logical_lines`在关闭行完成后才清除fill，使`└`与标签、代码共用连续背景。`code_block_closing_row_shares_background_without_leaking_into_following_text`以截图中的两条bash命令覆盖100/40列真实绘制，验证首行与续行起点一致、关闭行背景完整、后续普通正文不染色、原文及字节锚点保持。

## 第二轮视觉调整

后续普通问答与工具详情呈现已调整，见[消息呈现](#消息呈现)；本节保留前序阶段证据。

实现：`rendering::message_lines_localized`移除角色后合成空行；`ActivityGroup::lines_localized`在状态换行后添加装饰缩进；`settings_panel::draw`按内容测量语言页、分配留白并共用命中区域。

新增`role_header_touches_body_without_removing_source_blank_lines`、`language_panel_sizes_to_content_and_clicks_only_visible_options`、`language_panel_keeps_selection_and_scrollable_errors_in_low_windows`；扩展`expanded_wait_is_single_and_tool_spans_preserve_chinese_offsets`验证三语状态缩进及源字节定位。旧角色间距测试同步更新预期，阅读锚点、活动点击、草稿及Esc生命周期回归继续通过。

2026-10-23：253项TUI回归通过、6项默认忽略；另显式样例导出1项通过、14组实现画面生成、8组设计核对通过。极窄窗口名称可见及长错误末尾逐行滚动断言通过；集中复核问题已修复，本机已构建安装。见[交付记录](../../archive/2026-10-23-tui-visual-delivery.md)。真实终端观感待用户反馈。

## 共享几何

后续样式变化见[第二轮视觉调整](#第二轮视觉调整)；本节保留结构整理时的行为保持证据。

对应规则：CV-009 / 正文与终端呈现。

实现定位：`rendering::MainLayout`、`input_requested_height`、`input_content_width`、`InputGeometry`；`TuiRegions::conversation_content`；输入键盘分支与对话鼠标分支。

新增`input_editing_tracks_drawn_wrap_width_after_resize_and_edge_focus`验证中文列宽、缩放后上下移动与实际绘制光标一致、输入边缘点击只恢复焦点、小窗口清理命中区；`conversation_content_geometry_matches_wrapping_and_drawing_at_an_offset`验证非零原点正文换行、可视高度和绘制边界。既有`wrapped_activity_summary_click_uses_content_padding_and_f6_hint`、Unicode锚点、滚动条、多行输入及三语帮助间距回归共同保护跨区域行为。

2026-10-23执行：250项TUI测试通过、6项默认忽略；显式运行样例导出另1项通过。与`c8d8af3`版本重新导出的11组JSON完整比较，字符、前背景色、粗体、文本行和区域几何一致；构建安装成功。范围与复现方式见[交付记录](../../archive/2026-10-23-tui-geometry-delivery.md)。不宣称所有真实终端或新视觉样式已验收。

## 会话投影、恢复、正文与滚动

对应规则：CV-009: TUI is a sequential Session projection

**Evidence**:
- implementation: `src/tui.rs` — `run_loop`, `TuiState::new`, `TuiState::handle_key`, `TuiState::observe`, `draw_body`; `src/thread_store/projection.rs` — `project_display_history`; `src/agent/mod.rs` — `Agent::restored_session_view`
- recovery display tests: `tests/recovery_tool_display.rs` — `scoped_tool_facts_survive_checkpoint_partial_results_and_repeated_recovery`, `undelivered_answer_and_cancelled_turn_remain_explicit`; `src/tui.rs` — `restored_normal_tool_summaries_do_not_clutter_conversation`, `recovered_tool_details_are_scoped_collapsed_and_stable_during_live_activity`, `restored_view_preserves_exception_markers_and_hides_bodies_until_expanded`
- streaming implementation/tests: `src/tui/content_channel.rs`、`src/tui/content_tests.rs`；`src/model/{configured_wire_tests,responses_wire_tests}.rs` 与 `src/model/siwc/tests.rs` 的 gated HTTP 测试证明 terminal 前可见；`crates/responses-protocol/tests/content_preview.rs` 验证公共解析状态的有序投影与排除规则。
- markdown implementation/tests: `src/tui/conversation.rs` — `Conversation::replace_body`; `src/tui/markdown.rs` — `render`, `semantic_styles_code_indent_links_and_nested_lists_are_readable`, `unsupported_tables_html_and_footnotes_keep_visible_source`, `arbitrary_utf8_snapshot_prefixes_are_bounded_and_source_backed`; `src/tui.rs` — `same_message_content_growth_invalidates_layout_without_appending_an_entry`, `snapshot_updates_finalize_in_one_slot_and_match_one_shot_rendering`, `markdown_reflow_and_active_updates_preserve_historical_reading_anchor`, `only_answer_bodies_use_markdown_including_restored_answers`, `display_preview_stops_on_cancel_without_becoming_a_delivered_answer`, `successful_turn_replaces_preview_with_authoritative_final_text_once`
- syntax implementation/tests: `src/tui/markdown.rs` — `highlight_code`, `fenced_code_highlights_tokens_and_keeps_multiline_parser_state`, `common_fence_languages_highlight_without_leaking_state_between_blocks`, `highlighted_nested_code_preserves_unicode_wrapping_background_and_anchors`, `unknown_and_unspecified_code_keep_plain_color_and_inline_code_is_plain`
- timeline implementation/tests: `src/tui/timeline.rs` — `summarize`, `display`, `narrow_rows_keep_source_and_uncertain_result_before_tool_name`, `output_error_does_not_rewrite_prior_start_event`, `unicode_crop_respects_terminal_columns_and_one_row`, `model_failure_and_cancellation_are_distinct_facts`
- tests: `src/tui.rs` — `esc_signals_cancellation_without_waiting_for_the_ui_loop`, `ctrl_c_exits_tui_even_during_a_turn_but_esc_does_not`, `input_submits_only_when_idle_and_ctrl_q_exits_only_when_idle`, `conversation_scroll_is_available_without_leaving_input`, `conversation_navigation_remains_available_while_a_turn_runs`, `conversation_scroll_follows_new_content_until_the_user_scrolls_up`, `tab_only_switches_between_input_and_timeline`, `mouse_wheel_scrolls_the_region_under_the_pointer`, `tool_body_stays_collapsed_until_the_selected_trace_is_expanded`, `long_detail_uses_prewrapped_dimensions_and_opens_at_top`, `recovery_events_are_visible_before_new_turn_events`, `conversation_scrollbar_appears_only_when_wrapped_content_overflows`, `conversation_draws_a_scrollbar_thumb_only_for_overflowing_content`, `conversation_scrollbar_can_be_clicked_and_dragged`, `input_cursor_uses_terminal_columns_and_keeps_a_complete_visible_suffix`, `context_gauge_tracks_measurement_warning_and_compaction_states`; `tests/history_display_scale.rs` — `five_hundred_turns_and_repeated_checkpoints_restore_as_one_timeline`

## 活动组交互

对应规则：CV-009: TUI is a sequential Session projection

**活动证据**：`src/tui/activity_tests.rs`的`real_tool_events_update_one_group_and_successful_finish_closes_it`、`mouse_and_keyboard_share_node_identity_and_manual_choice_survives_finish`、`node_source_anchor_survives_other_expansion_resize_and_collapses_to_summary`、`restored_turn_scope_keeps_duplicate_call_ids_and_checkpoint_without_running_state`；`tests/m4_0_live_observation.rs::accepted_batch_details_precede_skipped_tools_and_are_published_once`。活动显示已获用户体验反馈验收；这些确定性技术证据不覆盖所有宿主终端差异。

## 过程回复分组与恢复

对应规则：CV-009: TUI is a sequential Session projection

过程回复证据：`src/tui/activity_tests.rs` 的 `process_replies_share_manual_fold_and_keep_tool_detail_independent`、`restored_process_replies_keep_turn_order_and_survive_cancel_failure_and_interrupt`、`process_reply_source_anchor_survives_tools_new_messages_and_resize`，以及 `process_reply_is_readable_inside_work_group_before_tool_and_final_answer` 和 `process_reply_without_tools_and_final_answer_have_separate_display_lifetimes`。当前集成验证与体验边界见 STATUS。

## 过程流式生命周期

对应规则：CV-009: TUI is a sequential Session projection

流式证据：`src/tui/content_tests.rs` — `process_channel_coalesces_all_messages_and_flushes_before_acceptance`、`process_stream_updates_in_place_promotes_and_preserves_manual_fold`、`process_stream_retry_discards_attempt_and_failure_keeps_audit_without_late_revival`；`tests/process_stream.rs` 验证执行尝试身份、提交映射与取消边界。源消息身份到正式身份由模型投影提供，UI 不靠正文配对。

## 成功耗时

对应规则：CV-009: TUI is a sequential Session projection

实现：`src/tui/elapsed.rs`、`conversation::Conversation::set_elapsed`；证据：`elapsed_footer_is_muted_metadata_and_invalidates_layout`、`recovered_elapsed_belongs_only_to_last_successful_answer_and_missing_stays_absent` 及该模块实时成功/失败/取消测试。计时来源见 `agent-runtime` 的 AR-001。

## 托管会话与命令

对应规则：CV-010: Managed conversations remain outside the workspace

**Evidence**:
- implementation: `src/main.rs` — `run_managed_tui`; `src/conversation_catalog.rs`; `src/tui.rs` — `run_blank`, `refresh_sessions`, `TuiState::handle_session_key`；`src/tui/session_picker.rs` — `SessionPopup::handle_key`、`filter`；`src/tui/rendering.rs` — `draw`
- command presentation: `src/tui.rs` — `TuiState::slash_suggestions`；`src/tui/rendering.rs` — `draw_slash_suggestions`；`src/tui.rs` — `slash_menu_resolves_aliases_to_canonical_commands_and_chinese_guidance`。候选按正式命令去重，别名前缀命中正式命令并提示别名，补全使用正式命令，完整别名可直接执行同一动作；中文用途按宽度使用单行或双行展示，确认只填入命令。
- tests: `tests/conversation_catalog.rs`; `src/main.rs` — `no_arguments_selects_managed_tui_for_the_current_directory`, `debug_compaction_profile_is_explicit_and_works_with_managed_tui`; `src/tui.rs` — `session_activity_is_rendered_relatively_and_degrades_when_unknown`, `session_and_new_slash_commands_are_local_actions`, `slash_completion_filters_navigates_and_fills_before_execution`, `slash_completion_is_drawn_above_the_input`, `session_popup_switches_and_requires_two_delete_keys`, `session_popup_refuses_to_delete_the_running_current_thread`

## 底部间距

实现：`src/tui/rendering.rs::input_geometry`、`draw`、`draw_input`。测试：`composer_help_spacing_follows_visible_bottom_row_in_each_locale`覆盖三语普通输入、错误反馈、长输入行数提示、反馈和待发挤压可见高度、窄屏提示不可见、低窗口、不可编辑运行和设置弹窗；既有光标、阅读锚点及小尺寸回归继续保留。[真实生产渲染样例](../../assets/tui-spacing/implemented/index.html)与修改前快照逐cell对照，验证范围和安装结果见[交付记录](../../archive/2026-10-23-composer-spacing-delivery.md)。

## 队列布局

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：`src/tui/rendering.rs::draw`；`src/tui/steering_tests.rs::queue_growth_keeps_model_anchored_to_composer_in_wide_and_narrow_layouts`。其原阶段未运行限制已由后续完整回归补齐，阶段证据见[正文验证边界](../tui-conversation.md#verification-limits-and-history)；真实终端体验与自动化验证分开。

## 工作节点与显示段

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：timeline_segment_tests.rs 的 steer_segments_share_disclosure_and_keep_late_tool_output_in_its_original_slot、commentary_precedes_existing_final_preview_and_committed_answer_is_a_boundary、preview_reconciliation_and_retry_preserve_later_segment_node_identity、restored_segments_match_live_durable_message_order_and_share_final_outcome。

## 启动交付与回执

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：steering_tests.rs 的 starting_inputs_queue_and_failure_keeps_one_recoverable_user_message、idle_queue_and_managed_handoff_use_the_same_start_identity，以及 content_tests.rs 的真实运行时回执测试。交付和验证状态见 STATUS。

## 取消后合并重提

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：`steering_integration_tests.rs` 的 `cancelled_turn_merges_unrecorded_steers_into_one_replacement_turn`、单条取消重提及迟到回执测试，`steering_tests.rs` 的 `merged_steer_start_failure_or_second_cancel_preserves_text_without_restarting`，以及 `pending_inputs.rs` 的部分确认与合并来源去重测试；产品体验与理解复核状态以 [STATUS](../../STATUS.md) 为准。

布局定位：`header_is_one_row_with_centered_capacity_and_right_model_reasoning`及既有TestBackend导出覆盖布局与点击坐标；测试名称保留原标识，当前摆放规则见能力正文 CV-010 与 CV-011。

### 会话目录补充回归

- session regressions: `tests/conversation_catalog.rs` — `custom_titles_are_independent_of_history_and_survive_reopening`, `rename_failure_retains_history_and_cleanup_failure_still_reports_deleted`, `duplicate_titles_do_not_merge_identity_or_reorder_sessions`, `catalog_user_text_survives_compaction_without_changing_records`；`src/tui.rs` — `session_rename_is_modal_and_preserves_search_on_cancel`, `session_rename_save_failure_keeps_the_editor_for_retry`, `session_rename_allows_reset_and_refresh_selects_matching_neighbor`, `deleting_current_keeps_filtered_candidates_over_a_fresh_blank_background`, `deleting_last_candidate_keeps_empty_list_and_query`。既有会话交互已获用户验收；这些测试的阶段执行记录及终端体验边界见[正文验证边界](../tui-conversation.md#verification-limits-and-history)。

### 自动标题

- automatic title: `src/conversation_title.rs` — `TitleTasks`、`generate`、`eligible`及6项离线测试；`tests/conversation_catalog.rs` — `generated_titles_are_once_only_and_manual_reset_rejects_late_results`、`generated_title_cannot_revive_deleted_thread_or_override_legacy_manual_title`。首个成功回合触发、后台失败回退、手动决定优先及调用边界归[界面契约](../../contracts/INTERFACE_CONTRACT.md)。
