# tui-conversation 实现与回归定位

本页按[能力正文](../tui-conversation.md)的稳定规则定位当前实现和具名回归；列出测试不表示已执行。执行批次、诊断演进和验收记录见[历史记录](../../archive/2026-10-23-tui-capability-evidence-history.md)。

## 权限选择与审批呈现

实现：`src/tui/permission_approval.rs`的`PermissionModePanel`拥有选档/Full确认，`PermissionApprovalPanel::approval_content`和`draw_compact`拥有人工摘要、完整详情与分区布局；`src/tui.rs::TuiState::sync_tool_reviews`按当前完整调用身份投影Auto pending，`EventReader`区分人工前台和普通取消；`src/tui/activity.rs::ToolNode`只将reviewing作为临时呈现，并由结构化receipt派生结果标签。宿主范围和危险原因来源见[权限证据](restricted-commands.md#审批呈现与执行来源)。

摘要与布局：`permission_scope_summary_hides_script_and_ids_and_separates_choices`核对普通扩权隐藏脚本/长ID/JSON而保留范围与理由、详情完整及实际空行；`trusted_scope_and_host_risk_define_summary_even_for_escalated_arguments`核对有限扩权不误报完整权限、危险+扩权不隐藏命令风险；`long_summary_has_scroll_notice_and_blank_rows_before_choices_and_help`核对滚动提示、长尾可达与决策分区。窄高/三语定位`compact_panels_preserve_selection_and_scroll_in_small_localized_screens`。

详情和决定隔离：`compact_approval_details_return_does_not_submit_a_decision`、`compact_approval_preserves_complete_arguments_and_request_navigation`、`request_navigation_responds_only_to_displayed_child`、`foreground_approval_preserves_draft_and_underlying_settings`。Full及动态模式标签定位`full_access_requires_a_separate_explicit_confirmation`和`running_status_reads_current_mode_directly_and_keeps_it_visible_in_narrow_windows`。

Auto非模态和取消：`automatic_review_is_nonmodal_and_does_not_consume_foreground_keys`、`automatic_review_projects_tool_state_and_preserves_composer_input`、`automatic_review_projection_requires_the_current_full_identity`、`automatic_review_projection_does_not_override_started_or_terminal_tools`、`automatic_fallback_to_user_keeps_the_manual_modal`、`reader_cancels_current_turn_during_background_review_without_cancelling_child`及`reader_does_not_cancel_parent_when_child_request_arrives_before_ui_refresh`。回执结果显示定位`src/tui/activity.rs::tests::approval_result_labels_use_receipt_facts_and_keep_review_distinct_from_execution`；持久回执的显示定位`restored_receipt_is_visible_as_evidence_without_changing_raw_result`。

`export_permission_ui_buffers`显式导出生产TestBackend离线夹具，配合[绘制样例说明](../../assets/permission-design/README.md)检查真实字符/颜色和几何；插图不是原生终端截图。实际运行批次与用户验收记录从STATUS进入，不从上述测试名推导真实reviewer质量或全平台覆盖。

## 文件路径引用

实现：`src/file_search.rs`的`FileSearchSource::new`／`scan`／`scan_with_ignored`和`FileIndex::search`拥有受权限的扫描、根内忽略规则和模糊匹配；`src/tui/file_popup.rs::FilePopup`拥有查询范围、当前打开的忽略项模式、过期结果拒绝及候选绘制；`src/tui/file_search_interaction.rs::FileSearchUi`与`TuiState::handle_file_popup_key`负责Shared任务、模式关联缓存、空闲准入、取消收尾和键盘分发。`src/tui/input_editor.rs::insert_file_path`只插入普通路径文字；组合入口为`src/model_runtime.rs::SessionFactory::file_search_source`及`src/main.rs`注入。

搜索回归：`discovers_files_directories_hidden_names_and_nested_ignore_rules`、`fuzzy_matches_case_and_unicode_with_byte_indices_and_stable_ranking`、`permissions_filter_names_and_denied_ignore_files_are_not_read`、`cancellation_and_root_failure_are_explicit`、`excessive_ignore_files_and_directory_depth_are_reported`、`directory_listing_caps_visited_entries_and_temporary_path_storage`。链接／控制字符路径另由平台适用的`skips_links_and_control_character_paths`定位，不将某一平台的执行结果推广为所有平台。

弹窗回归：`token_uses_full_suffix_and_unicode_byte_range`、`changing_query_invalidates_rows_and_old_results`、`equal_query_at_another_occurrence_reuses_rows_with_current_range`、`dismissal_lasts_until_token_changes_or_cursor_leaves`、`candidate_count_navigation_and_narrow_rendering_are_bounded`、`restricted_and_limited_empty_results_remain_distinguishable`。

忽略项切换回归：`including_ignored_paths_keeps_permissions_and_git_exclusions_without_reading_rules`覆盖主动包含、权限／`.git`边界、忽略文件不读及深度上限；`ignored_mode_clears_candidates_and_resets_when_popup_closes`、`ignored_mode_remains_visible_in_a_short_popup`覆盖复位和短窗口；`ignored_files_toggle_discards_candidates_without_editing_or_submitting`、`mode_toggle_rebuilds_index_and_reopening_does_not_reuse_included_paths`、`mode_toggle_rejects_old_scan_and_matching_results_for_the_same_query`覆盖F9、活动Turn不新扫、缓存和迟到结果隔离。三语模式文案归`localized_popup_preserves_translations_and_keyboard_symbols`。

编辑与交付回归：`file_completion_quotes_spaces_and_preserves_following_text`、`file_completion_keeps_paste_payload_and_separates_line_break`、`file_completion_preserves_an_existing_skill_identity`、`completion_confirms_before_submit_queue_or_steer_and_keeps_plain_text`、`escape_dismisses_before_turn_cancellation_and_no_match_enter_submits`、`supervised_scan_matches_latest_query_and_running_turn_uses_cache`、`running_turn_defers_new_scan_and_quiesce_waits_for_real_worker_exit`。执行批次与安装结果由[STATUS](../../STATUS.md)记录；本页只定位测试，不声称覆盖真实终端使用或全部恢复环境。

## 路径与命令分发

持续生命周期新增回归：`operations_keep_identity_and_terminal_states_absorb_late_updates` 覆盖三种终态和同内容不增加 revision；`operations_reject_handles_from_other_views_even_with_same_entry_id` 验证视图身份隔离；`pending_operation_coalesces_and_preserves_notice_order` 验证首次显示前合并；`operation_product_updates_relocalize_and_copy_the_current_text` 验证语言和复制；`transient_status_replaces_withdraws_and_adapts_agent_facts`、`transient_group_slot_keeps_source_identity_as_nodes_grow` 验证公共状态适配和稳定槽位；`idle_operation_animation_is_visible_only_and_never_changes_content` 验证无 Agent 运行时的动效及内容稳定性。以上位于 `src/tui/display_messages.rs`，执行证据由阶段记录拥有。

公共通知定位：`src/tui/display_messages.rs::notify_local` 与 `flush_local_notices`，`steering.rs::commit_answer` 和 TuiState 的工具／终态处理负责安全边界；`rendering.rs` 的 LocalNotice／LocalError 样式负责历史展示。具名回归包括 `local_notice_waits_for_committed_answer_without_duplicate_final_or_preview_loss`、`local_notice_waits_for_sample_acceptance_then_flushes_before_tool_execution`、`local_notice_flushes_after_failure_and_cancellation`、`local_notice_is_compact_localized_copyable_and_redraw_stable` 和 `local_notice_does_not_reappear_in_a_rebuilt_view`；Skills 调用归属见 `skills_interaction.rs` 中 `local_notice` 定向测试。持续操作／状态定位同模块的 `OperationHandle`、`TransientStatus` 与生命周期测试，状态适配位于 `activity.rs::RunActivity::transient_status`。

对应规则：Scoped UI feedback

**Evidence**: `src/tui.rs` — `slash_command_token`、`TuiState::handle_key`、`slash_paths_and_explicit_literal_input_submit_as_text`、`unknown_slash_command_reports_only_name_and_preserves_entire_draft`；既有`alias_completion_and_direct_submission_share_one_command`与`scoped_feedback_unknown_command_keeps_draft_and_remains_readable`覆盖别名及拒绝后编辑。

## 操作反馈与历史验证

对应规则：Scoped UI feedback

**Evidence**: `src/tui.rs` 的 `scoped_feedback_*` 11 个场景测试覆盖未知命令、会话失败刷新、恢复失败、并存配置条件、运行期模型拒绝、换模后保留操作错误历史、公共消息中的长提示全文、左侧空白与模型配色、非阻断配置详情、切换失败返回列表、读取失败与清理告警并存。

## 选择与纯文本复制

右键粘贴：`src/tui/selection.rs` — `queue_paste`、`composer_accepts_paste`、`service_clipboard`；`src/tui/selection_tests.rs` — `right_click_pastes_at_existing_cursor_using_normal_paste_without_submit`、`right_click_read_failure_or_empty_clipboard_preserves_draft`、`delayed_right_click_paste_is_discarded_after_edit_cursor_roundtrip_or_focus_loss`、`right_click_paste_respects_running_composer_and_modal_boundaries`。读写共享后台 `ClipboardWorker::request_read` / `request`，测试注入纯文本结果，不读取用户系统剪贴板。

对应规则：CV-009 的“选择与纯文本复制”。

**Evidence**：`src/tui/input_editor.rs` — `InputEditor::hit_test`、`begin_selection`、`extend_selection`、`edit_key`；`src/tui/selection.rs` — `CopyDocument`、`TuiState::handle_selection_event`、`service_clipboard`、`register_readonly_surface`；`src/tui/clipboard.rs` — `ClipboardWorker::request`、`poll`。渲染器消费 `ConversationLine::copy`，选择不从屏幕装饰反推源文本。

具名回归：`src/tui/selection_tests.rs` — `input_mouse_selection_uses_drawn_geometry_and_copies_plain_multiline_text`、`right_click_copy_failure_preserves_draft_and_selection`、`delayed_copy_success_does_not_clear_reselected_identical_input_range`、`ctrl_c_exit_and_running_escape_keep_existing_semantics_without_selection`、`markdown_copy_omits_soft_wraps_and_freezes_streaming_text_across_resize`、`tool_summary_drag_selects_but_stationary_click_toggles_disclosure`、`switching_from_readonly_to_conversation_copies_the_new_surface`。

边缘滚动：同文件的 `stationary_edge_drag_scrolls_conversation_and_stops_on_release`、`stationary_edge_drag_scrolls_input_without_changing_draft`；`advance_selection_scroll` 与实际鼠标事件共用命中和选区更新路径。长历史缓存成本由 `src/tui/performance_tests.rs::selection_large_history_benchmark` 提供可重复的离线基准入口，运行结果归交付记录。

字素与反向选择：`src/tui/input_editor.rs` — `movement_deletion_and_wrapping_preserve_graphemes`、`reverse_drag_replacement_and_collapse_use_byte_ranges`、`word_and_line_drag_preserve_anchor_unit`。文本投影：`src/tui/markdown.rs` — `copy_code_joins_soft_wraps_preserves_indent_and_hard_empty_rows`、`copy_markdown_uses_visible_semantics_without_container_markers`、`copy_table_keeps_column_fragments_separate_without_alignment_padding`。后台边界：`src/tui/clipboard.rs` — `blocked_backend_rejects_extra_requests_and_keeps_completion_identity`、`failures_are_reported_and_later_requests_reuse_one_thread`、`dropping_worker_does_not_wait_for_a_blocked_os_call`。后台与 UI 接线测试注入假剪贴板，不宣称覆盖真实宿主终端或系统粘贴体验。

## 表格、输入溢出和详情

对应规则：CV-009: TUI is a sequential Session projection

验证：`tables_align_unicode_and_stack_without_losing_values_or_anchors`、`nested_table_keeps_links_and_empty_code_rows_keep_panel_background`、`overflowing_input_reports_visible_rows_without_changing_draft`及既有会话/详情/历史阅读测试。

## 终端布局与帮助

对应规则：CV-009: TUI is a sequential Session projection

验证：`shell_blends_with_observed_host_gutter_and_footer_has_vertical_space`、`help_spacing_and_complete_key_hints_adapt_to_size_and_state`、`observation_panels_and_empty_left_footer_keep_their_spacing`。

## 消息呈现

对应规则：CV-009 / 正文与终端呈现。

- implementation: `src/tui/rendering.rs` — `message_lines_localized`、`conversation_display_line`、`draw_body`；`src/tui/elapsed.rs` — `append_footer`；`src/tui/activity.rs` — `indented_rows`、`ToolStatus::marker`、`marker_color`、`label`。
- message tests: `src/tui/rendering.rs` — `normal_messages_preserve_source_blank_lines_inside_user_padding`、`message_decoration_wraps_before_painting_and_retains_delivery_states`、`delivery_headers_are_plain_metadata_with_only_undelivered_highlighted`、`user_background_covers_only_message_rows_and_elapsed_touches_answer`。覆盖原文空行、背景留白、交付状态和源字节锚点。
- activity tests: `src/tui/activity.rs` — `tool_states_have_distinct_shapes_and_muted_details`、`tool_indentation_preserves_source_and_running_dot_across_widths`、`tool_detail_indentation_is_outside_source_bytes`、`group_title_is_neutral_and_contains_only_disclosure_and_count`、`expanded_wait_is_single_and_tool_spans_preserve_chinese_offsets`。覆盖三语状态符号、字重/颜色与缩进源位置；`running_tool_marker_is_static_and_does_not_schedule_animation` 确认工具标记静止。
- boundary test: `src/tui/activity_tests.rs` — `tool_group_and_answer_have_a_separate_visual_boundary`覆盖展开/折叠过程组与回答的分隔，分隔不作为可点击节点。

## 真实终端反馈诊断

对应规则：CV-009 / 按需绘制、可见块分隔与终端呈现。

- anchor test: `src/tui/presentation_regression_tests.rs` — `elapsed_followed_by_another_turn_keeps_ordered_positions_and_reading_anchor`，覆盖带耗时回答后的消息分隔位置单调，以及宽窄重排、追加消息时的阅读锚点。

- implementation: `src/tui/rendering.rs` — `update_conversation_viewport`；`src/tui/cursor_backend.rs` — `CursorBackend`；`src/tui.rs` — `draw_terminal`。
- spacing/redraw tests: `src/tui/presentation_regression_tests.rs` — `completed_empty_group_does_not_add_message_spacing`、`invisible_entries_do_not_create_leading_trailing_or_duplicate_separators`、`configuration_poll_requests_redraw_only_on_a_change`。使用本地模型及配置fixture，不请求远端服务。
- cursor tests: `src/tui/cursor_backend.rs` — `changed_frames_hide_before_paint_and_restore_only_after_position`、`cursor_only_motion_and_hidden_frames_do_not_toggle_visibility`、`cursor_position_cache_is_invalidated_by_screen_and_raw_operations`。记录Crossterm写入，检查动态帧、静态帧、仅移动光标及原始写入的命令顺序和缓存边界。
- failure tests: 同文件 — `synchronization_errors_attempt_end_and_preserve_original_error`、`synchronized_end_flush_failure_is_reported`、`hidden_frames_and_abandoned_draws_do_not_leak_pending_show`。
- code-block test: `src/tui/activity_tests.rs` — `code_block_closing_row_shares_background_without_leaking_into_following_text`覆盖关闭行背景、后续正文、缩进及原文字节锚点；实现位于 `src/tui/markdown.rs` — `render`。

这些确定性输出检查不测量宿主终端实际闪烁周期；历史诊断与修复结果只见[历史记录](../../archive/2026-10-23-tui-capability-evidence-history.md)。

## 第二轮视觉调整

保留既有章节锚点；当前消息呈现证据见[消息呈现](#消息呈现)。

语言弹窗实现：`src/tui/settings_panel.rs` — `draw`、`SettingsPanel::handle_mouse`。同文件测试：`language_panel_sizes_to_content_and_clicks_only_visible_options`、`language_panel_keeps_selection_and_scrollable_errors_in_low_windows`，覆盖三语内容测量、选项命中、极窄窗口名称可见及错误尾行滚动。

## 共享几何

对应规则：CV-009 / 正文与终端呈现。

- implementation: `src/tui/rendering.rs` — `MainLayout`、`input_requested_height`、`input_content_width`、`InputGeometry`；`src/tui.rs` — `TuiRegions::conversation_content`、输入键盘分支与对话鼠标分支。
- tests: `src/tui.rs` — `input_editing_tracks_drawn_wrap_width_after_resize_and_edge_focus`、`conversation_content_geometry_matches_wrapping_and_drawing_at_an_offset`，覆盖中文列宽、缩放后光标、输入边缘聚焦、小窗口命中清理及非零原点正文。
- consumer test: `src/tui/activity_tests.rs` — `wrapped_activity_summary_click_uses_content_padding_without_stealing_focus`。

## 会话投影、恢复、正文与滚动

对应规则：CV-009: TUI is a sequential Session projection

**Evidence**:
- implementation: `src/tui.rs` — `run_loop`, `TuiState::new`, `TuiState::handle_key`, `TuiState::observe`, `draw_body`; `src/thread_store/projection.rs` — `project_display_history`; `src/agent/mod.rs` — `Agent::restored_session_view`
- recovery display tests: `tests/recovery_tool_display.rs` — `scoped_tool_facts_survive_checkpoint_partial_results_and_repeated_recovery`, `undelivered_answer_and_cancelled_turn_remain_explicit`; `src/tui.rs` — `restored_normal_tool_summaries_do_not_clutter_conversation`, `recovered_tool_details_are_scoped_collapsed_and_stable_during_live_activity`, `restored_view_preserves_exception_markers_and_hides_bodies_until_expanded`
- streaming implementation/tests: `src/tui/content_channel.rs`、`src/tui/content_tests.rs`；`src/model/{configured_wire_tests,responses_wire_tests}.rs` 与 `src/model/siwc/tests.rs` 的 gated HTTP 测试证明 terminal 前可见；`crates/responses-protocol/tests/content_preview.rs` 验证公共解析状态的有序投影与排除规则。
- markdown implementation/tests: `src/tui/conversation.rs` — `Conversation::replace_body`; `src/tui/markdown.rs` — `render`, `semantic_styles_code_indent_links_and_nested_lists_are_readable`, `tables_render_values_and_html_and_footnotes_keep_visible_source`, `arbitrary_utf8_snapshot_prefixes_are_bounded_and_source_backed`; `src/tui.rs` — `same_message_content_growth_invalidates_layout_without_appending_an_entry`, `snapshot_updates_finalize_in_one_slot_and_match_one_shot_rendering`, `markdown_reflow_and_active_updates_preserve_historical_reading_anchor`, `only_answer_bodies_use_markdown_including_restored_answers`, `display_preview_stops_on_cancel_without_becoming_a_delivered_answer`, `successful_turn_replaces_preview_with_authoritative_final_text_once`
- syntax implementation/tests: `src/tui/markdown.rs` — `highlight_code`, `fenced_code_highlights_tokens_and_keeps_multiline_parser_state`, `common_fence_languages_highlight_without_leaking_state_between_blocks`, `highlighted_nested_code_preserves_unicode_wrapping_background_and_anchors`, `unknown_and_unspecified_code_keep_plain_color_and_inline_code_is_plain`
- timeline implementation/tests: `src/tui/timeline.rs` — `summarize`, `display_localized`, `event_facts_render_in_each_locale_without_changing_severity`, `unicode_crop_respects_terminal_columns_and_one_row`
- tests: `src/tui.rs` — `esc_signals_cancellation_without_waiting_for_the_ui_loop`, `ctrl_c_exits_tui_even_during_a_turn_but_esc_does_not`, `input_submits_only_when_idle_and_ctrl_q_exits_only_when_idle`, `conversation_scroll_is_available_without_leaving_input`, `conversation_navigation_remains_available_while_a_turn_runs`, `conversation_scroll_follows_new_content_until_the_user_scrolls_up`, `tab_only_switches_between_input_and_timeline`, `mouse_wheel_scrolls_the_region_under_the_pointer`, `tool_body_stays_collapsed_until_the_selected_trace_is_expanded`, `long_detail_uses_prewrapped_dimensions_and_opens_at_top`, `recovery_events_are_visible_before_new_turn_events`, `conversation_scrollbar_appears_only_when_wrapped_content_overflows`, `conversation_draws_a_scrollbar_thumb_only_for_overflowing_content`, `conversation_scrollbar_track_pages_and_thumb_drag_reaches_endpoints`, `input_editing_tracks_drawn_wrap_width_after_resize_and_edge_focus`, `context_gauge_tracks_measurement_warning_and_compaction_states`; `tests/history_display_scale.rs` — `five_hundred_turns_and_repeated_checkpoints_restore_as_one_timeline`

## 活动组交互

对应规则：CV-009: TUI is a sequential Session projection

**活动证据**：`src/tui/activity_tests.rs`的`real_tool_events_update_one_group_and_successful_finish_closes_it`、`mouse_disclosure_keeps_input_focus_and_manual_choice_survives_finish`?`retired_activity_shortcut_is_absent_from_help_in_each_locale`、`node_source_anchor_survives_other_expansion_resize_and_collapses_to_summary`、`restored_turn_scope_keeps_duplicate_call_ids_and_checkpoint_without_running_state`；`tests/m4_0_live_observation.rs::accepted_batch_details_precede_skipped_tools_and_are_published_once`。这些确定性技术证据不覆盖所有宿主终端差异。

## 过程回复分组与恢复

对应规则：CV-009: TUI is a sequential Session projection

过程回复证据：`src/tui/activity_tests.rs` 的 `process_replies_share_manual_fold_and_keep_tool_detail_independent`、`restored_process_replies_keep_turn_order_and_survive_cancel_failure_and_interrupt`、`process_reply_source_anchor_survives_tools_new_messages_and_resize`，以及 `process_reply_is_readable_inside_work_group_before_tool_and_final_answer` 和 `process_reply_without_tools_and_final_answer_have_separate_display_lifetimes`。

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

实现：`src/tui/rendering.rs::input_geometry`、`draw`、`draw_input`。测试：`composer_help_spacing_follows_visible_bottom_row_in_each_locale`覆盖三语普通输入、错误反馈、5行到6行溢出边界及长输入行数提示，确认提示出现前后快捷键紧接卡片；同时覆盖反馈和待发挤压可见高度、窄屏提示不可见、低窗口、不可编辑运行和设置弹窗。既有光标、阅读锚点及小尺寸回归继续保留。

## 队列布局

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：`src/tui/rendering.rs::draw`；`src/tui/steering_tests.rs::queue_growth_keeps_model_anchored_to_composer_in_wide_and_narrow_layouts`。

## 工作节点与显示段

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：timeline_segment_tests.rs 的 steer_segments_share_disclosure_and_keep_late_tool_output_in_its_original_slot、commentary_precedes_existing_final_preview_and_committed_answer_is_a_boundary、preview_reconciliation_and_retry_preserve_later_segment_node_identity、restored_segments_match_live_durable_message_order_and_share_final_outcome。

## 启动交付与回执

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：steering_tests.rs 的 starting_inputs_queue_and_failure_keeps_one_recoverable_user_message、idle_queue_and_managed_handoff_use_the_same_start_identity，以及 content_tests.rs 的真实运行时回执测试。

## 取消后合并重提

对应规则：CV-011: Queue/Steer client projection and serial delivery

证据：`steering_integration_tests.rs` 的 `cancelled_turn_merges_unrecorded_steers_into_one_replacement_turn`、单条取消重提及迟到回执测试，`steering_tests.rs` 的 `merged_steer_start_failure_or_second_cancel_preserves_text_without_restarting`，以及 `pending_inputs.rs` 的部分确认与合并来源去重测试。

布局定位：`header_is_one_row_with_centered_capacity_and_right_model_reasoning`及既有TestBackend导出覆盖布局与点击坐标；测试名称保留原标识，当前摆放规则见能力正文 CV-010 与 CV-011。

### 文字拖尾扫光

- `src/tui/text_animation.rs`：`sweep_moves_right_with_a_longer_trail_and_repeats_without_hiding`、`span_boundaries_do_not_restart_sweep_or_split_grapheme_brightness`、`sweep_preserves_background_modifiers_and_source`、`soft_wraps_continue_one_cell_coordinate_space_and_keep_emoji_intact` 覆盖方向、亮度、样式、组合字符和跨行连续性。
- `activity_tests.rs` 的 `animated_refresh_is_visible_only_and_does_not_mutate_layout_identity` 与 `display_messages.rs` 的 `idle_operation_animation_is_visible_only_and_never_changes_content` 覆盖可见性、终态、复制与身份不变。
- `performance_tests.rs` 的 `text_animation_tui_benchmark` 为离线显式运行项，对同一布局交错测量静态／扫光完整绘制；包含短状态、折行混合文字及 0／500／5000 条历史，不包含真实终端 I/O。

### 会话目录补充回归

- session regressions: `tests/conversation_catalog.rs` — `custom_titles_are_independent_of_history_and_survive_reopening`, `rename_failure_retains_history_and_cleanup_failure_still_reports_deleted`, `duplicate_titles_do_not_merge_identity_or_reorder_sessions`, `catalog_user_text_survives_compaction_without_changing_records`；`src/tui.rs` — `session_rename_is_modal_and_preserves_search_on_cancel`, `session_rename_save_failure_keeps_the_editor_for_retry`, `session_rename_allows_reset_and_refresh_selects_matching_neighbor`, `deleting_current_keeps_filtered_candidates_over_a_fresh_blank_background`, `deleting_last_candidate_keeps_empty_list_and_query`。

### 自动标题

- automatic title: `src/conversation_title.rs` — `TitleTasks`、`generate`、`eligible`及同模块离线测试；`tests/conversation_catalog.rs` — `generated_titles_are_once_only_and_manual_reset_rejects_late_results`、`generated_title_cannot_revive_deleted_thread_or_override_legacy_manual_title`。首个成功回合触发、后台失败回退、手动决定优先及调用边界归[界面契约](../../contracts/INTERFACE_CONTRACT.md)。

### 标题动效

实现入口：`src/tui/window_title.rs`的`Activity`、`WindowTitle`，以及`src/tui.rs`的`TuiState::title_activity`与宿主循环。

- 时间与基础标题：`activity_prefix_changes_on_time_boundaries_and_idle_keeps_the_base_title`覆盖300ms圆点单向循环、静态人工操作提示及Idle移除前缀；`titles_use_project_and_optional_name_without_terminal_controls`保留标题来源、控制字符过滤和长度边界。
- 体验修订（2026-11-12）：用户反馈标题栏比例字体下旋转线条宽度不同且过快，工作前缀改为每300ms移动一格的`[●··]`往返点，等待操作改为静态`[?]`。`working_frames_keep_the_same_glyphs_for_proportional_title_fonts`校验各工作帧包含相同字符；时间测试同时校验等待标记不随时间变化且不请求动画tick。`cargo test --bin codebase-agent title --offline`为12项通过，格式和差异检查通过；实际宿主字体像素效果仍待体验。
- 状态与交接：`title_activity_prioritizes_real_approval_even_when_parent_is_idle`覆盖父方空闲/运行时真实子方Ask优先及响应后恢复；既有`permissions_command_switches_actual_session_mode_without_submitting_a_turn`、`blank_startup_opens_permissions_without_an_agent_or_approval_broker`补充普通选档不误报审批的断言。`idle_submit_and_managed_handoff_use_the_same_start_identity`覆盖首问启动交接与失败；`ordinary_cancel_restores_queue_before_existing_draft_without_sending`及`compact_success_continues_queue_failure_preserves_it_and_cancel_restores_draft`覆盖取消中及压缩各类终态。
- 执行证据（2026-11-12）：`cargo test --bin codebase-agent tui:: --offline`为512项通过、11项忽略；`cargo fmt --all -- --check`及差异检查通过。新增动画与真实Ask测试均先观察到预期行为失败再实现。
- 静态复核：标题更新位于正文重绘判断外，50ms tick的标题条件不设置正文重绘标记；原最后成功写入去重及Drop恢复路径保留。该结论不是独立的事件循环或宿主终端自动化验证。真实标签页、任务栏预览及退出恢复效果仍需用户体验。
- 顺序修订（2026-11-12）：改为三帧从左到右单向循环，每帧仍为300ms；时间测试覆盖900ms回到首帧及第二轮各帧。`cargo test --bin codebase-agent tui::window_title:: --offline`为3项通过，格式与差异检查通过。本次按用户要求只交付源码，不替换安装。

## 公共反馈、诊断侧栏退役与Esc

`display_messages::report_input_feedback` 将输入失败即时投影到公共消息区；`rejected_input_is_a_public_message_and_preserves_the_draft`、`scoped_feedback_long_input_error_has_a_visible_and_scrollable_full_text_route`覆盖草稿保留及长错误阅读。`retired_observation_keys_leave_conversation_and_draft_unchanged`覆盖宽窄正文与退役按键；`recovery_actions_remain_public_without_a_diagnostic_panel`覆盖恢复提示不随重绘重复。

`TuiState::escape_cancels_turn`向EventReader发布前台归属；`rapid_completion_escape_waits_for_foreground_ownership`、`skills_escape_closes_foreground_before_cancelling_turn`和`rapid_settings_escape_is_ordered_and_never_cancels_the_active_turn`覆盖快速候选/设置关闭、草稿保留及下一Esc取消。主对话分段仍由`timeline_segment_tests.rs`覆盖，该文件不是退役诊断时间线。


## 长历史增量布局

对应规则：CV-009 / 历史阅读、选择与显示缓存。2026-12-03 的同机隔离测量，基线生产代码 `e4358d8`；两边使用相同的 `performance_tests::large_history_tui_benchmark`（含本次新增末尾预览更新测量），不是拿旧 Windows 测量作优化分母。

### 选择与边界

- 基线事实：稳态只绘制可见行，但任何消息变化都会复制所有缓存行、重建全部复制坐标和动画几何。10k轮追加/流式更新重复消耗约180–225ms，稳态约0.2ms，瓶颈不在终端的可见行绘制。
- implementation：`rendering.rs::update_conversation_viewport` 按同宽、消息ID及revision保留不变前缀；`CachedMessageLayout::end_row`标出完整消息边界，重建只从该边界开始。`selection.rs::CopyDocument::replace_suffix`复用原列优先表格复制规则，空的present行仍参与硬换行；动画后缀也不截断同一消息组。`conversation.rs::group_for_message`在已持有消息时直接查原组别，避免冷布局再逐消息扫描ID。无新增依赖/事实来源/模型或持久化改动。
- 未做虚拟化、分页恢复、History瘦身、新搜索或复制行为；冷恢复、全宽重排和更改很早的消息仍可能处理完整历史。不关闭“超大历史TUI增量/按需布局优化”Deferred，也不宣称整个后续范围已完成。

### 成熟实现对照

- [Codex transcript layout](https://github.com/openai/codex/blob/89461ea6833832b0551ce24ee32205824d5c108d/codex-rs/tui/src/transcript_view/layout.rs)，本机只读源码 `89461ea`，Apache-2.0：按entry/版本/宽度复用TextLayout，测量与绘制共享布局，阅读源锚点独立于可见行。借用“不可变历史与可变尾部分开”的原则，不复制其源码或直接替换CBA的复制/选区模型。
- [OpenCode session](https://github.com/anomalyco/opencode/blob/cbe71595e1f370ff91b3081872b96bbe56519c41/packages/tui/src/routes/session/index.tsx)，本机只读源码 `cbe7159`，MIT：OpenTUI/Solid按尾部先挂载、接近顶部再补前段并保留位置。与CBA的Ratatui精确全历史行数及复制坐标契约不同，本波不直接迁入。
- [Ratatui Paragraph 0.30.2](https://docs.rs/ratatui/0.30.2/ratatui/widgets/struct.Paragraph.html)与[0.30说明](https://ratatui.rs/highlights/v030/)：CBA锁定0.30.2；容器Layout缓存与会话文本缓存不是同一件事，未为解决本问题切换库或开启无关feature。以上为代码/官方文档依据，不是这些产品的本机体验测评。

### 同机前后量级

Apple M4、16GiB、macOS26.5.2、Rust1.93.1、release；独立target，编译后在无团队高负载的窗口顺序运行。每版3次独立进程，表格为每次操作p50的中位数（毫秒），不是90次原始样本的合并p50。数据生成、样本数及120×40/80×40/160×40窗口见基准指南；冷绘每进程1次，文件缓存通常已热。

| 回合 | cold draw 前→后 | 追加 前→后 | 流式末尾 前→后 | resize 前→后 |
| --- | --- | --- | --- | --- |
| 500 | 53.433→60.750 | 8.712→0.191 | 8.941→0.194 | 41.738→41.353 |
| 5,000 | 436.320→408.936 | 93.744→0.210 | 96.122→0.205 | 471.024→443.311 |
| 10,000 | 991.881→803.135 | 183.029→0.401 | 203.611→0.250 | 1181.705→889.495 |

10k追加的每轮p50范围为181.56–184.05→0.253–0.567ms，流式196.19–225.56→0.222–0.255ms；候选三次报告的p95最大值分别0.749/0.751ms。稳态0.211→0.282ms、滚动0.252→0.296ms，差异低于0.1ms，不据此宣称稳态更快。500轮冷绘波动53.18–71.57→55.36–62.72ms，不保证冷绘每次改善；10k resize仍可超过1s。选择500/5000条普通文本的独立基准通过，候选5000条快照约0.461ms、缓存拖动p50约0.236ms，仅1/20样本，不作总体延迟保证。

### 正确性与真实入口

- 新增 `layout_cache_tests` 5条：不变前缀行/复制cells分配保留（基线红→候选绿）；Unicode/Markdown表格/空组/耗时/增删改/宽度循环与强制重排逐项等价；空present前缀；选择快照冻结与释放回当前revision；中段插入与删除序列。既有TUI定向suite 517通过、11个opt-in忽略，未将被忽略的真实服务测试记为已测。
- 正常release CLI以独立HOME、隔离工作区和合成5,000轮合法JSONL，通过 `--resume` 在macOS PTY启动。实际Crossterm路径核查尾部5000、Ctrl+Home首轮0001、PageDown、Ctrl+End、120→80→120列、中文草稿保留、Ctrl+Q退出码0；无模型请求，无用户配置/历史/剪贴板读写。
- TestBackend涵盖真实布局、样式、字格和buffer差异，不涵盖终端I/O；PTY补充正常入口和输入/恢复路径，不是人工Terminal.app视觉、系统IME或系统剪贴板验收。未测Windows/Linux原生终端、峰值内存、超长单条回答和全部工具详情展开，不外推用户设备卡顿或模型延迟。原始合成日志与PTY字节记录保留在本任务本地verification证据，不入Git。
